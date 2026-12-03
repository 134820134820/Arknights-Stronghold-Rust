use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, BuffTicker, Calculation, DamageEvent, hooks::Hooks,
};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_bluep_1", "skchr_bluep_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let desc = string(raw, "description", "");
    let extra = desc
        .split_once("额外攻击")
        .and_then(|(_, rest)| rest.split_once("个目标"))
        .map(|(n, _)| {
            if n == "一" {
                1
            } else {
                n.parse().unwrap_or(0)
            }
        })
        .unwrap_or(0);
    if extra > 0 {
        skill.max_targets = Some(1 + extra);
    }
    if skill.id == "skchr_bluep_1" {
        skill.kind = SkillKind::Instant;
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.0));
    } else {
        attack_bonus(skill, bb);
    }
    let t = &d["namedTalents"][0]["bb"];
    unit.kit_config = Some(Rc::new(Poison {
        duration: n(t, "duration", 0.0),
        damage: n(t, "poison_damage", 0.0),
        // MAR-Y "范围内存在地面敌人时攻击速度+8" (moduleBb attack_speed)
        ground: n(&d["moduleTalents"], "attack_speed", 0.0),
    }));
    Ok(())
}

#[derive(Clone, Copy, Debug)]
struct Poison {
    duration: f64,
    damage: f64,
    ground: f64,
}

const GROUND: &str = "bluep:ground";

fn poison_tick(battle: &mut Battle, bearer: usize, buff: &Buff) {
    let t = &battle.actors()[bearer];
    if !t.alive {
        return;
    }
    // bluep_t_1 with the shared poison template: NoSourceDamage MAGICAL, _attackType BUFF, _setOriginalSource false —
    // no source (bond riders keyed on a source do not answer it) and no credit
    let mut dmg = DamageEvent::new(None, DamageType::Arts, buff.ticker.unwrap().data);
    dmg.attack_type = AttackType::Buff;
    dmg.calculation = Calculation::Precomputed;
    dmg.tags = vec!["talent", "dot", "bluep:poison"];
    battle.deal_damage(bearer, dmg);
}

// 神经毒素: every main attack hit (re)applies a 1 s arts tick, refresh 'extend' (the clock is kept).
fn poison_hit(battle: &mut Battle, target: usize, d: &mut DamageEvent) {
    let Some(i) = d.source.filter(|_| d.is_attack) else {
        return;
    };
    let Some(c) = battle.actors()[i].unit_config::<Poison>().copied() else {
        return;
    };
    let t = &battle.actors()[target];
    if !(c.duration > 0.0 && c.damage > 0.0) || !t.is_enemy() || !t.alive {
        return;
    }
    let key = format!("bluep:poison:{}", i + 1);
    let a = battle.actor_mut(target);
    if let Some(mut b) = a.buffs().iter().find(|b| b.key == key).cloned() {
        b.left = b.left.max(c.duration);
        a.put(b);
        return;
    }
    let mut buff = Buff::new(&key, Value::Null);
    buff.left = c.duration;
    buff.source = Some(i);
    buff.ticker = Some(BuffTicker {
        interval: 1.0,
        acc: 0.0,
        data: c.damage,
        tick: poison_tick,
    });
    a.put(buff);
}

// battle.every(0.1): the module's ATK speed while a ground enemy is in range.
fn ground_tick(battle: &mut Battle, i: usize, ground: f64) {
    let a = &battle.actors()[i];
    let want = a.alive
        && battle
            .current_range_targets(i, true, false, None, 0)
            .iter()
            .any(|&j| !battle.actors()[j].is_flying());
    let has = a.buffs.iter().any(|b| b.key == GROUND);
    if want && !has {
        battle
            .actor_mut(i)
            .put(Buff::new(GROUND, json!({"aspd": ground})));
    } else if !want && has {
        battle.actor_mut(i).remove(GROUND);
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_damage_hit.on(0, false, poison_hit);
    hooks.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Poison>().copied() {
            if c.ground > 0.0 {
                b.every_owned_effect(i, 0.1, false, move |b| {
                    ground_tick(b, i, c.ground);
                    true
                });
            }
        }
    });
}
