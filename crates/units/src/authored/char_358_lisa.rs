use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, StatusEvent};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_lisa_1", "skchr_lisa_2", "skchr_lisa_3"];

// shared/tier5.js AURA_IV / AURA_DUR: whileOn period and the lifetime of each refreshed aura buff.
const AURA_IV: f64 = 0.25;
const AURA_DUR: f64 = 0.5;
const SP_AURA: &str = "aura:spRecovery";

#[derive(Clone, Debug)]
struct Lisa {
    support_sp: f64,
    fragile: f64,
    boost: f64,
    heal_ratio: f64,
    module_sp: f64,
    /// S3 狐火渺然 is the selected skill: its grid selects the allies that regenerate.
    fox: Option<Range>,
}

#[derive(Debug, Default)]
struct FoxClock {
    slow: f64,
    heal: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let val = |key, default| n(bb, key, default);
    let mut fox = None;
    match skill.id.as_str() {
        "skchr_lisa_1" => {
            // mods() drops zero entries
            for (key, name) in [("atk", "atkPct"), ("attack_speed", "aspd")] {
                if val(key, 0.0) != 0.0 {
                    push_mod(&mut skill.mods, name, val(key, 0.0));
                }
            }
        }
        "skchr_lisa_2" => {
            skill.kind = SkillKind::Toggle;
            if val("atk", 0.0) != 0.0 {
                attack_bonus(skill, bb);
            }
            skill.max_targets = Some(val("attack@max_target", 2.0).max(1.0) as usize);
        }
        _ => {
            skill.range = grid(&raw["rangeGrid"]);
            skill.attack.no_attack = true;
            skill.attack.enabled = true;
            fox = Some(skill.range.clone().unwrap_or_default());
        }
    }
    let t1 = &d["namedTalents"][1]["bb"];
    unit.install_owned_hooks = Some(install_owner);
    unit.kit_config = Some(Rc::new(Lisa {
        support_sp: n(&d["namedTalents"][0]["bb"], "sp_recovery_per_sec", 0.0),
        fragile: n(t1, "damage_scale", 1.0) - 1.0,
        boost: val("scale_delta_to_one", 1.0),
        heal_ratio: val("attack@atk_to_hp_recovery_ratio", 0.0),
        // talent(chess, -1): the module blackboard, elite pieces only
        module_sp: if d["golden"] == true {
            n(&d["moduleTalents"], "sp_recovery_per_sec", 0.0)
        } else {
            0.0
        },
        fox,
    }));
    Ok(())
}

fn kit(b: &Battle, i: usize) -> Option<Lisa> {
    b.actors()[i].unit_config::<Lisa>().cloned()
}

fn isolated(a: &simcore_engine::engine::Actor) -> bool {
    a.buffs.iter().any(|x| x.flags["isolated"] == true)
}

fn timed(key: &str, left: f64, source: Option<usize>, mods: Value) -> Buff {
    let mut buff = Buff::new(key, mods);
    buff.left = left;
    buff.source = source;
    buff
}

fn fox_key(i: usize) -> String {
    format!("lisa:fox:{}", i + 1)
}

fn sp_aura(b: &mut Battle, i: usize, value: f64) {
    if !b.actors()[i].alive {
        return;
    }
    for j in allies_for(b, i) {
        let a = &b.actors()[j];
        if !a.is_operator() || a.profession() != Some("SUPPORT") {
            continue;
        }
        let current = a.buffs.iter().find(|x| x.key == SP_AURA);
        if current
            .is_some_and(|x| x.mods()["spRecoveryFlat"].as_f64().unwrap_or(0.0) > value + 1e-9)
        {
            continue;
        }
        b.actor_mut(j).put(timed(
            SP_AURA,
            AURA_DUR,
            None,
            json!({"spRecoveryFlat": value}),
        ));
    }
}

/// 画地为牢: every 停顿 enemy on her range carries the talent's 脆弱 (×scale_delta_to_one while S3 runs).
fn fragile_aura(b: &mut Battle, i: usize, k: &Lisa) {
    if !b.actors()[i].alive {
        return;
    }
    let v = k.fragile * if b.actors()[i].active { k.boost } else { 1.0 };
    for e in b.current_range_targets(i, true, false, None, 0) {
        let a = &b.actors()[e];
        if a.alive && a.buffs.iter().any(|x| x.key == "sluggish") {
            let mut event = StatusEvent::new(Status::Fragile, AURA_DUR);
            event.value = Some(v);
            b.apply_status(Some(i), e, event);
        }
    }
}

fn fox_tick(b: &mut Battle, i: usize, k: &Lisa, grid: &Range) {
    let clock = b.actor_mut(i).content_mut().get_or_default::<FoxClock>();
    clock.slow += DT;
    let slow = clock.slow >= AURA_IV;
    if slow {
        clock.slow = 0.0;
    }
    if slow {
        for e in b.current_range_targets(i, true, false, None, 0) {
            b.status(i, e, Status::Sluggish, AURA_DUR);
        }
    }
    let clock = b.actor_mut(i).content_mut().get_or_default::<FoxClock>();
    clock.heal += DT;
    if clock.heal < 1.0 {
        return;
    }
    clock.heal -= 1.0;
    if !(k.heal_ratio > 0.0) {
        return;
    }
    // hpRegen until the next refresh (a little longer so it never lapses); the skill end removes it
    let v = b.actors()[i].s.atk * k.heal_ratio;
    let key = fox_key(i);
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        if a.is_enemy() || !a.alive || a.hidden || a.device || (j != i && isolated(a)) {
            continue;
        }
        if b.inside_range(i, j, grid) {
            b.actor_mut(j)
                .put(timed(&key, 1.25, Some(i), json!({"hpRegen": v})));
        }
    }
}

fn fox_end(b: &mut Battle, i: usize) {
    if !kit(b, i).is_some_and(|k| k.fox.is_some()) {
        return;
    }
    let key = fox_key(i);
    for j in 0..b.actors().len() {
        if !b.actors()[j].is_enemy() && b.actors()[j].buffs.iter().any(|x| x.key == key) {
            b.actor_mut(j).remove(&key);
        }
    }
}

fn install_owner(b: &mut Battle, owner: usize) {
    // talents install in order (技力光环·辅助, 画地为牢), then the kit's module aura.
    let i = owner;
    let Some(k) = kit(b, i) else {
        return;
    };
    if k.support_sp > 0.0 {
        let value = k.support_sp;
        b.every_owned_effect(owner, AURA_IV, false, move |b| {
            sp_aura(b, i, value);
            true
        });
    }
    if k.fragile > 0.0 {
        let k = k.clone();
        b.every_owned_effect(owner, AURA_IV, false, move |b| {
            fragile_aura(b, i, &k);
            true
        });
    }
    if k.module_sp > 0.0 {
        let sp = k.module_sp;
        b.every_owned_effect(owner, AURA_IV, false, move |b| {
            if b.actors()[i].alive && !b.current_range_targets(i, true, false, None, 0).is_empty() {
                b.actor_mut(i).put(timed(
                    "lisa:module",
                    AURA_DUR,
                    None,
                    json!({"spRecoveryFlat": sp}),
                ));
            }
            true
        });
    }
    if k.fox.is_none() {
        return;
    }
    let h = b.hooks_mut();
    h.on_skill_open.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if kit(b, i).is_some_and(|k| k.fox.is_some()) {
            *b.actor_mut(i).content_mut().get_or_default::<FoxClock>() = FoxClock {
                slow: AURA_IV,
                heal: 0.0,
            };
        }
    });
    h.on_skill_tick.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(k) = kit(b, i) {
            if let Some(grid) = &k.fox {
                fox_tick(b, i, &k, grid);
            }
        }
    });
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            fox_end(b, i);
        }
    });
}
