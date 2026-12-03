use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, SkillActivation};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_podego_1", "skchr_podego_2"];
const GARDEN: &str = "talent:podego";

#[derive(Debug)]
struct Podego {
    aura: f64,
    sp: f64,
    duration: f64,
    scale: f64,
    healing: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let healing = k.id == SKILLS[0];
    if healing {
        attack_bonus(k, bb);
        k.attack.enabled = true;
        k.attack.damage = Some(DamageType::Heal);
        k.attack.heal_count = Some(1);
        k.trigger_heal = Some(true);
    } else {
        k.kind = SkillKind::Instant;
    }
    unit.install_owned_hooks = Some(install_podego);
    unit.kit_config = Some(Rc::new(Podego {
        aura: n(&d["namedTalents"][0]["bb"], "atk", 0.),
        sp: n(&d["moduleTalents"], "sp_recovery_per_sec", 0.),
        duration: n(bb, "projectile_delay_time", 5.),
        scale: n(bb, "atk_scale", 0.),
        healing,
    }));
    Ok(())
}

fn aura(b: &mut Battle, i: usize, value: f64) {
    let a = &b.actors()[i];
    if !a.alive || a.hidden {
        return;
    }
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        if !a.alive
            || a.is_enemy()
            || a.is_device()
            || j != i && a.is_isolated()
            || !a.is_operator()
            || a.profession() != Some("SUPPORT")
            || a.buffs().iter().any(|f| {
                f.key == GARDEN
                    && f.source != Some(i)
                    && n(f.mods(), "atkPct", 0.) > value
                    && f.left > 0.05
            })
        {
            continue;
        }
        let mut buff = Buff::new(GARDEN, json!({"atkPct":value}));
        buff.left = 0.5 + 0.1;
        buff.source = Some(i);
        b.actor_mut(j).put(buff);
    }
}

fn install_podego(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Podego>().unwrap();
    let (value, sp, healing) = (c.aura, c.sp, c.healing);
    if value != 0. {
        b.every_owned_effect(i, 0.5, true, move |b| {
            aura(b, i, value);
            true
        });
    }
    super::tier1::sp_time_bonus(b, i, sp, super::tier1::enemy_in_range);
    let h = b.hooks_mut();
    if healing {
        h.on_tick.on_owned(i, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            if b.actors()[i].can_act() {
                b.activate_ready_skill(i, SkillActivation::DefaultTrigger);
            }
        });
    } else {
        h.on_skill_open.on_owned(i, 0, false, |b, i, skill| {
            if b.hook_owner() != Some(i) || skill.id != SKILLS[1] {
                return;
            }
            let a = &b.actors()[i];
            let c = a.unit_config::<Podego>().unwrap();
            let amount = a.attack() * c.scale;
            let mut pulses = c.duration.round().max(1.) as usize;
            let (x, y) = b
                .current_range_targets(i, true, false, None, 1)
                .first()
                .map_or_else(
                    || {
                        let (x, y) = a.position();
                        match a.dir.as_str() {
                            "UP" => (x, y + 1.),
                            "DOWN" => (x, y - 1.),
                            "LEFT" => (x - 1., y),
                            _ => (x + 1., y),
                        }
                    },
                    |&j| b.actors()[j].position(),
                );
            b.every_effect(1., true, move |b| {
                for j in b.foes_in_radius((x, y), 0.9) {
                    b.status(i, j, Status::Sluggish, 1.05);
                    b.status(i, j, Status::Silence, 1.05);
                    let mut hit =
                        DamageEvent::legacy(Some(i), DamageType::Arts, amount, vec!["dot", "zone"]);
                    hit.is_skill = true;
                    hit.can_dodge = false;
                    b.deal_damage(j, hit);
                }
                pulses -= 1;
                pulses > 0
            });
        });
    }
}
