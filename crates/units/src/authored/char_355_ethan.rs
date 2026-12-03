use super::*;
use simcore_engine::engine::{Battle, Buff, BuffTicker, DamageEvent, StatusEvent};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_ethan_1", "skchr_ethan_2"];
const S2: &str = "skchr_ethan_2";

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let s1 = skill.id != S2;
    if s1 {
        skill.kind = SkillKind::Passive;
    } else {
        attack_bonus(skill, bb);
    }
    let t = &d["namedTalents"][0]["bb"];
    unit.install_owned_hooks = Some(install_ethan);
    unit.kit_config = Some(Rc::new(Ethan {
        poison: if s1 {
            n(bb, "attack@poison_damage", 0.0)
        } else {
            0.0
        },
        poison_for: if s1 {
            n(bb, "attack@duration", 0.0)
        } else {
            0.0
        },
        range_slow: n(&d["moduleTalents"], "move_speed", 0.).abs(),
        bind_chance: n(t, "prob", 0.0),
        bind_for: n(t, "frozen_duration", 0.0),
        skill_scale: if s1 { 1.0 } else { n(bb, "talent_scale", 1.0) },
    }));
    Ok(())
}

#[derive(Clone, Copy, Debug)]
struct Ethan {
    poison: f64,
    poison_for: f64,
    range_slow: f64,
    bind_chance: f64,
    bind_for: f64,
    skill_scale: f64,
}

// [ASSUMED] upstream: a 1 s arts tick of the blackboard damage, base calculation.
fn poison_tick(battle: &mut Battle, bearer: usize, buff: &Buff) {
    // the shared poison template: NoSourceDamage MAGICAL, _attackType BUFF, _setOriginalSource false — no source, no
    // credit (bond riders keyed on a source do not answer it)
    if buff.source.is_some() && battle.actors()[bearer].alive {
        let mut dmg = DamageEvent::new(None, DamageType::Arts, buff.ticker.unwrap().data);
        dmg.attack_type = simcore_engine::engine::AttackType::Buff;
        dmg.tags = vec!["talent", "dot", "ethan:poison"];
        battle.deal_damage(bearer, dmg);
    }
}

fn install_ethan(battle: &mut Battle, unit: usize) {
    let c = *battle.actors()[unit].unit_config::<Ethan>().unwrap();
    let value = c.range_slow;
    if value > 0. {
        battle.every_owned_effect(unit, 0.25, true, move |battle| {
            if battle.actors()[unit].alive && !battle.actors()[unit].hidden {
                for target in battle.range_targets_in_index_order(unit, false) {
                    let mut slow = StatusEvent::new(Status::Slow, 0.45);
                    slow.value = Some(value);
                    battle.apply_status(Some(unit), target, slow);
                }
            }
            true
        });
    }
    let hooks = battle.hooks_mut();
    if c.poison > 0. && c.poison_for > 0. {
        hooks.on_damage_hit.on_owned(unit, 0, false, poison);
    }
    if c.bind_chance > 0. && c.bind_for > 0. {
        hooks.on_damage_hit.on_owned(unit, 0, false, bind);
    }
}

fn attack_source(battle: &Battle, target: usize, d: &DamageEvent) -> Option<usize> {
    d.source.filter(|&i| {
        battle.hook_owner() == Some(i)
            && d.is_attack
            && battle.actors()[target].is_enemy()
            && battle.actors()[target].alive
    })
}

fn poison(battle: &mut Battle, target: usize, d: &mut DamageEvent) {
    let Some(i) = attack_source(battle, target, d) else {
        return;
    };
    let c = *battle.actors()[i].unit_config::<Ethan>().unwrap();
    let mut b = Buff::new(&format!("ethan:poison:{}", i + 1), Value::Null);
    b.left = c.poison_for;
    b.source = Some(i);
    b.ticker = Some(BuffTicker {
        interval: 1.0,
        acc: 0.0,
        data: c.poison,
        tick: poison_tick,
    });
    battle.actor_mut(target).put(b);
}

fn bind(battle: &mut Battle, target: usize, d: &mut DamageEvent) {
    let Some(i) = attack_source(battle, target, d) else {
        return;
    };
    let c = *battle.actors()[i].unit_config::<Ethan>().unwrap();
    let p = if battle.actors()[i].active {
        c.bind_chance * c.skill_scale
    } else {
        c.bind_chance
    };
    if battle.rng_draw() < p {
        battle.status(i, target, Status::Bind, c.bind_for);
    }
}
