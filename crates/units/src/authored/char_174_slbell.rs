use super::tier3::{aura, aura_clear};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, StatusEvent, hooks::Hooks};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_slbell_1", "skchr_slbell_2"];
const S1: &str = "skchr_slbell_1";
const SHRED: &str = "skill:slbell_shred";
const SLOW: &str = "skill:slbell_aspd";

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    // S2 自然震慑: DEF / RES cut on every enemy in range; S1 传音回响: 2 targets, enemy ASPD cut.
    let skill_mods = if skill.id == S1 {
        skill.max_targets = Some(
            n(bb, "attack@max_target", n(bb, "max_target", 1.0))
                .floor()
                .max(1.0) as usize,
        );
        json!({"aspd": n(bb, "attack_speed", 0.0)})
    } else {
        // chess_skill_attributes.tsv skchr_slbell_2 AuraAbility slbell_s_2: DEF and MAGIC_RESISTANCE are FINAL_SCALER
        // (negative values: x(1 + v)).
        let mut m = json!({"defMul": crate::layers::final_scaler(n(bb, "def", 0.0))});
        let mr = n(bb, "magic_resistance", 0.0);
        if mr != 0.0 {
            if mr.abs() < 1.0 {
                m["resMul"] = json!((1.0 + mr).max(0.0));
            } else {
                m["resFlat"] = json!(mr);
            }
        }
        m
    };
    // 双响: the trait's target count
    let mt = n(t1, "attack@max_target", 1.0).floor();
    if mt > 1.0 {
        unit.profile.max_targets = mt as usize;
    }
    unit.install_owned_hooks = Some(install_fragile);
    unit.kit_config = Some(Rc::new(Slbell {
        key: if skill.id == S1 { SLOW } else { SHRED },
        skill_mods,
        hp_ratio: n(t0, "hp_ratio", 0.4),
        fragile: n(t0, "damage_scale", 1.0),
        weaken: match (&d["traitBb"]["atk"], &d["traitBb"]["duration"]) {
            (atk, duration) if !atk.is_null() && !duration.is_null() => {
                Some((num(atk).unwrap_or(0.1).abs(), num(duration).unwrap_or(2.0)))
            }
            _ => None,
        },
    }));
    Ok(())
}

#[derive(Debug)]
struct Slbell {
    key: &'static str,
    skill_mods: Value,
    hp_ratio: f64,
    fragile: f64,
    weaken: Option<(f64, f64)>,
}

fn skill_aura(battle: &mut Battle, i: usize) {
    let Some(c) = battle.actors()[i].unit_config::<Slbell>() else {
        return;
    };
    let (key, m) = (c.key, c.skill_mods.clone());
    aura(battle, i, key, 0.0, &|_, _| Some(m.clone()));
}

fn fragile_aura(battle: &mut Battle, i: usize) {
    let Some(c) = battle.actors()[i].unit_config::<Slbell>() else {
        return;
    };
    let (thr, value) = (c.hp_ratio, c.fragile - 1.0);
    if value <= 0.0 {
        return;
    }
    // weak[aura] ON_BUFF_TRIGGER: condition false -> FinishDerivedBuff, and the aura leaving takes its derived weak
    // with it, so her grant goes at the check where the enemy recovers or leaves (or she is gone); the strongest
    // remaining fragile from others then holds.
    let held = std::mem::take(
        &mut battle
            .actor_mut(i)
            .content_mut()
            .get_or_default::<FragileHeld>()
            .0,
    );
    let holder = &battle.actors()[i];
    if !holder.alive || holder.hidden {
        for j in held {
            battle.withdraw_strongest(j, Status::Fragile.key(), i);
        }
        return;
    }
    let keys = holder.range_keys().to_vec();
    let targets: Vec<_> = (0..battle.actors().len())
        .filter(|&j| {
            let x = &battle.actors()[j];
            x.is_enemy()
                && x.alive
                && !x.hidden
                && !x.device
                && battle.body_in_keys(j, &keys)
                && x.hp_ratio() < thr
        })
        .collect();
    for &j in &held {
        if !targets.contains(&j) {
            battle.withdraw_strongest(j, Status::Fragile.key(), i);
        }
    }
    for &j in &targets {
        // Refreshed every 0.1 s with a 0.25 s life while the condition holds.
        let mut event = StatusEvent::new(Status::Fragile, 0.25);
        event.value = Some(value);
        battle.apply_status(Some(i), j, event);
    }
    battle
        .actor_mut(i)
        .content_mut()
        .get_or_default::<FragileHeld>()
        .0 = targets;
}

#[derive(Debug, Default)]
struct FragileHeld(Vec<usize>);

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_main_attack_hit.on(0, false, |b, unit, target, _| {
        if let Some((value, duration)) = b.actors()[unit]
            .unit_config::<Slbell>()
            .and_then(|c| c.weaken)
        {
            let mut event = StatusEvent::new(Status::Weaken, duration);
            event.value = Some(value);
            b.apply_status(Some(unit), target, event);
        }
    });
    hooks.on_skill_open.on(0, false, |b, i, _| skill_aura(b, i));
    hooks
        .on_skill_tick
        .on_kit::<Slbell>(|b, i, _| skill_aura(b, i));
    hooks.on_skill_end.on(0, false, |b, i, _| {
        if let Some(key) = b.actors()[i].unit_config::<Slbell>().map(|c| c.key) {
            aura_clear(b, i, key);
        }
    });
}

fn install_fragile(b: &mut Battle, i: usize) {
    b.every_owned_effect(i, 0.1, true, move |b| {
        fragile_aura(b, i);
        true
    });
}
