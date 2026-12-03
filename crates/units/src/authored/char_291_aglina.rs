use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, hooks::Hooks};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_aglina_1", "skchr_aglina_2", "skchr_aglina_3"];

// shared/tier5.js AURA_IV / AURA_DUR: whileOn period and the lifetime of each refreshed aura buff.
const AURA_IV: f64 = 0.25;
const AURA_DUR: f64 = 0.5;
const WEIGHTLESS: &str = "aglina:weightless";

#[derive(Clone, Copy, Debug)]
struct Aglina {
    field_aspd: f64,
    part_time_hp: f64,
    module_sp: f64,
    weightless: bool,
}

/// S3 clock and the weightless buffs this unit applied (JS keeps `data.src`, not a buff source).
#[derive(Debug, Default)]
struct WeightlessClock(f64, Vec<(usize, u64)>);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let val = |key, default| n(bb, key, default);
    // mods() drops zero entries
    if val("atk", 0.0) != 0.0 {
        attack_bonus(skill, bb);
    }
    match skill.id.as_str() {
        "skchr_aglina_1" => {}
        "skchr_aglina_2" => {
            // ratioBat: a positive value below 1 is the new interval ratio, else flat seconds ÷ base BAT.
            let v = val("base_attack_time", 0.0);
            let bat = n(&d["stats"], "bat", 1.0);
            let pct = if v > 0.0 && v < 1.0 {
                v - 1.0
            } else if v != 0.0 {
                (v / if bat != 0.0 { bat } else { 1.0 }).max(-0.9)
            } else {
                0.0
            };
            bat_layered(&d["skill"], &mut skill.mods, pct);
            skill.attack.attack_scale = Some(val("damage_scale", 1.0));
            skill.attack.enabled = true;
        }
        _ => {
            skill.range = grid(&raw["rangeGrid"]);
            skill.max_targets = Some(val("attack@max_target", 1.0).max(1.0) as usize);
            skill.attack.enabled = true;
        }
    }
    // trait: no normal attack while S2 / S3 is off
    if skill.id != "skchr_aglina_1" {
        unit.profile.no_attack_unless_skill = true;
    }
    unit.kit_config = Some(Rc::new(Aglina {
        field_aspd: n(&d["namedTalents"][0]["bb"], "attack_speed", 0.0),
        part_time_hp: n(&d["namedTalents"][1]["bb"], "hp_recovery_per_sec", 0.0),
        module_sp: n(&d["moduleTalents"], "sp_recovery_per_sec", 0.0),
        weightless: skill.id == "skchr_aglina_3",
    }));
    unit.install_owned_hooks = Some(install_auras);
    Ok(())
}

fn kit(b: &Battle, i: usize) -> Option<Aglina> {
    b.actors()[i].unit_config::<Aglina>().copied()
}

fn pulse(b: &mut Battle, j: usize, key: &str, mods: Value) {
    let mut buff = Buff::new(key, mods);
    buff.left = AURA_DUR;
    b.actor_mut(j).put(buff);
}

fn weightless(b: &mut Battle, i: usize) {
    let left = b.actors()[i].time_left.max(0.1);
    for e in 0..b.actors().len() {
        let a = &b.actors()[e];
        if !a.is_enemy() || !a.alive || a.buffs.iter().any(|x| x.key == WEIGHTLESS) {
            continue;
        }
        let mut buff = Buff::new_status(WEIGHTLESS, json!({"massFlat": -1}));
        buff.left = left;
        let seq = b.actors()[e].assign_buff_seq(&mut buff);
        b.actor_mut(e).put(buff);
        let clock = b
            .actor_mut(i)
            .content_mut()
            .get_or_default::<WeightlessClock>();
        clock.1.push((e, seq));
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, _| {
        if kit(b, i).is_some_and(|k| k.weightless) {
            *b.actor_mut(i)
                .content_mut()
                .get_or_default::<WeightlessClock>() = WeightlessClock::default();
            weightless(b, i);
        }
    });
    h.on_skill_tick.on_kit::<Aglina>(|b, i, _| {
        if !kit(b, i).is_some_and(|k| k.weightless) {
            return;
        }
        let clock = b
            .actor_mut(i)
            .content_mut()
            .get_or_default::<WeightlessClock>();
        clock.0 += DT;
        if clock.0 >= AURA_IV {
            clock.0 = 0.0;
            weightless(b, i);
        }
    });
    h.on_before_skill_cleanup.on(0, false, end_weightless);
}

fn end_weightless(b: &mut Battle, i: usize) {
    if !kit(b, i).is_some_and(|k| k.weightless) {
        return;
    }
    let applied = std::mem::take(
        &mut b
            .actor_mut(i)
            .content_mut()
            .get_or_default::<WeightlessClock>()
            .1,
    );
    for (e, seq) in applied {
        if b.in_enemy_list(e)
            && b.actors()[e].buffs.iter().any(|x| x.key == WEIGHTLESS && x.seq == seq)
        {
            b.actor_mut(e).remove(WEIGHTLESS);
        }
    }
}

fn install_auras(b: &mut Battle, i: usize) {
    let k = kit(b, i).unwrap();
    // talents install in order (加速力场, 兼职工作), then the kit's module aura.
    if k.field_aspd != 0.0 {
        b.every_owned_effect(i, AURA_IV, false, move |b| {
            if b.actors()[i].alive {
                for j in allies_for(b, i) {
                    pulse(b, j, "aglina:field", json!({"aspd": k.field_aspd}));
                }
            }
            true
        });
    }
    // an HP-regeneration attribute: 禁疗 does not stop it
    if k.part_time_hp > 0.0 {
        b.every_owned_effect(i, AURA_IV, false, move |b| {
            if b.actors()[i].alive && !b.actors()[i].active {
                for j in allies_for(b, i) {
                    pulse(b, j, "aglina:parttime", json!({"hpRegen": k.part_time_hp}));
                }
            }
            true
        });
    }
    if k.module_sp > 0.0 {
        b.every_owned_effect(i, AURA_IV, false, move |b| {
            if b.actors()[i].alive && !b.current_range_targets(i, true, false, None, 0).is_empty() {
                pulse(
                    b,
                    i,
                    "aglina:module",
                    json!({"spRecoveryFlat": k.module_sp}),
                );
            }
            true
        });
    }
}
