use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Flag, StatusEvent};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_aurora_1", "skchr_aurora_2"];

#[derive(Clone, Copy, Debug)]
struct Aurora {
    sp_rate: Option<f64>,
    sp_ratio: f64,
    regen: f64,
    s1: bool,
    resist: f64,
    stun: f64,
    cold: f64,
    frozen_scale: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    let s1 = skill.id == SKILLS[0];
    if s1 {
        skill.kind = SkillKind::Duration;
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.0));
        push_mod(&mut skill.mods, "blockCnt", n(bb, "block_cnt", 0.0));
    } else {
        skill.kind = SkillKind::Ammo;
        // The season's skill text supplies nine rounds at both strengths.
        skill.ammo = 9;
        skill.attack.enabled = true;
        attack_bonus(skill, bb);
        bat_layered(&d["skill"], &mut skill.mods, n(bb, "base_attack_time", 0.0));
    }
    unit.install_owned_hooks = Some(install_aurora);
    unit.kit_config = Some(Rc::new(Aurora {
        sp_rate: num(&d["traitBb"]["sp_recover_ratio"]).map(|rate| (1.0 + rate).max(0.0)),
        sp_ratio: n(talent, "sp_ratio", 0.5),
        regen: n(talent, "hp_recovery_per_sec_by_max_hp_ratio", 0.0),
        s1,
        resist: (-n(bb, "one_minus_status_resistance", 0.0)).clamp(0.0, 0.95),
        stun: n(bb, "stun", 0.0),
        cold: n(bb, "attack@cold", 0.0),
        // Against a frozen target, multiply the attack after
        // applying the skill's own ATK bonus and before defence.
        frozen_scale: n(bb, "atk_scale", 1.0),
    }));
    Ok(())
}

fn refresh(battle: &mut Battle, unit: usize) {
    let actor = battle.actor_mut(unit);
    let Some(config) = actor.unit_config::<Aurora>().copied() else {
        return;
    };
    let duel = actor.alive && !actor.is_blocking();
    let rest = actor.alive
        && config.regen > 0.0
        && !actor.active
        && actor.current_sp_cost().is_some_and(|cost| {
            actor.skill_points() <= cost * config.sp_ratio + 1e-9
        });
    for (key, wanted) in [("aurora:duel", duel), ("aurora:rest", rest)] {
        let present = actor.buffs.iter().any(|buff| buff.key == key);
        if wanted && !present {
            let mut buff = if key == "aurora:rest" {
                let mut buff = Buff::new(key, json!({"hpRegenRatio": config.regen}));
                buff.flags = json!({"disarm": true});
                buff
            } else {
                Buff::new(
                    key,
                    config
                        .sp_rate
                        .map_or(Value::Null, |v| json!({"spRecoveryMul": v})),
                )
            };
            if key == "aurora:duel" && config.sp_rate.is_none() {
                buff.flags = json!({"noSp": true});
            }
            actor.put(buff);
        } else if !wanted && present {
            actor.remove(key);
        }
    }
}

fn install_aurora(b: &mut Battle, unit: usize) {
    let hooks = b.hooks_mut();
    hooks
        .on_tick
        .on_owned(unit, 0, false, |b, _| refresh(b, b.hook_owner().unwrap()));
    hooks
        .on_battle_start
        .on_owned(unit, 0, false, |b| refresh(b, b.hook_owner().unwrap()));
    hooks.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            refresh(b, i);
        }
    });
    hooks
        .on_damage_hit
        .on_owned(unit, 0, false, |b, target, dmg| {
            if b.hook_owner() != dmg.source {
                return;
            }
            let Some(source) = dmg.source else { return };
            let actor = &b.actors()[source];
            if let Some(config) = actor.unit_config::<Aurora>() {
                if !config.s1
                    && actor.active
                    && dmg.is_attack
                    && b.actors()[target].flag(Flag::Freeze)
                {
                    dmg.amount *= config.frozen_scale;
                }
            }
        });
    hooks
        .on_skill_open
        .on_owned(unit, 0, false, |b, unit, skill| {
            if b.hook_owner() != Some(unit) {
                return;
            }
            if let Some(config) = b.actors()[unit].unit_config::<Aurora>() {
                if config.s1 && config.resist > 0.0 {
                    let mut event = StatusEvent::new(Status::Resist, b.actors()[unit].time_left);
                    event.value = Some(config.resist);
                    debug_assert!(skill.kind == SkillKind::Duration);
                    b.apply_status(Some(unit), unit, event);
                }
            }
        });
    hooks
        .on_before_skill_cleanup
        .on_owned(unit, 0, false, |b, unit| {
            if b.hook_owner() != Some(unit) {
                return;
            }
            if let Some(config) = b.actors()[unit].unit_config::<Aurora>() {
                if config.s1 && config.stun > 0.0 {
                    b.status(unit, unit, Status::Stun, config.stun);
                }
            }
        });
    hooks
        .on_attack_hit
        .on_owned(unit, 0, false, |b, unit, target, impact| {
            if b.hook_owner() != Some(unit) {
                return;
            }
            if let Some(config) = b.actors()[unit].unit_config::<Aurora>() {
                if !config.s1
                    && impact.is_skill()
                    && config.cold > 0.0
                    && !b.actors()[target].flag(Flag::Freeze)
                {
                    b.status(unit, target, Status::Cold, config.cold);
                }
            }
        });
}
