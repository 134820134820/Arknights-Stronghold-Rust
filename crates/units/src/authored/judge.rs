use simcore_engine::engine::{Beat, Cadence, First};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Attr, Battle, Buff, DamageEvent, hooks::Hooks};

const S1: &str = "skchr_judge_1";
const S2: &str = "skchr_judge_2";
const S3: &str = "skchr_judge_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const BARRIER: &str = "talent:judge:barrier";
const THORNS: &str = "judge:thorns";
const CHARGED: &str = "skill:judge:charged";
const PROTECT: &str = "protect";
const ALONE: &str = "trait:judge:alone";
// The own tile and the eight around it.
const X4: &[[i32; 2]] = &[
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];
const S2_FIRST: f64 = 0.9;
const S2_EVERY: f64 = 1.;

#[derive(Debug)]
struct Judgment {
    cap: f64,
    born: f64,
    kill: f64,
    skill: f64,
    thorn_scale: f64,
    blocked_damage: f64,
    alone_atk: f64,
    alone_def: f64,
    gavel: f64,
    charged_atk: f64,
    stun: f64,
    protect: f64,
    shield_scale: f64,
    atonement: f64,
    area: Option<Vec<[i32; 2]>>,
}

#[derive(Debug, Default)]
struct State {
    full: bool,
    charged: bool,
    next_pulse: Beat,
}

pub(super) fn configure(
    u: &mut UnitContent,
    data: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let trait_bb = &data["traitBb"];
    let bb = &data["skill"]["bb"];
    let talents = &data["namedTalents"];
    let defense = &talents[0]["bb"];
    match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Charges;
            skill.attack.enabled = true;
        }
        S2 => {
            skill.kind = SkillKind::Duration;
            skill.attack.no_attack = true;
        }
        S3 => {
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
            bat_layered(
                &data["skill"],
                &mut skill.mods,
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
            push_mod(&mut skill.mods, "taunt", n(bb, "taunt_level", 0.));
        }
        _ => return Err(format!("unsupported Judge skill {}", skill.id)),
    }
    let thorn_scale = n(&talents[1]["bb"], "atk_scale", 0.);
    if thorn_scale > 0. {
        // Reserve its position before static bonds and garrison buffs.
        u.install_owned_hooks = Some(install_thorns);
        u.talents.push(Talent::Permanent {
            key: THORNS.into(),
            mods: Vec::new(),
        });
    }
    u.kit_config = Some(std::sync::Arc::new(Judgment {
        cap: n(defense, "max_hp_ratio", 3.), // barrier cap as a multiple of max HP
        born: n(defense, "born_hp_ratio", 0.),
        kill: n(defense, "kill_hp_ratio", 0.),
        skill: n(bb, "hp_ratio", 0.),
        thorn_scale,
        blocked_damage: n(trait_bb, "damage_scale", 1.),
        alone_atk: n(trait_bb, "atk", 0.),
        alone_def: n(trait_bb, "def", 0.),
        gavel: n(bb, "atk_scale_2", 0.),
        charged_atk: n(bb, "judge_s_1_enhance_checker.atk_scale", 1.),
        stun: n(bb, "stun", 0.),
        protect: n(bb, "damage_resistance", 0.),
        shield_scale: n(bb, "shield_scale", 0.),
        atonement: n(bb, "atk_scale", 0.),
        area: grid(&data["skill"]["rangeGrid"]).filter(|area| !area.is_empty()),
    }));
    Ok(())
}

// A top-up keeps the existing barrier instance, even an empty one.
fn gain(battle: &mut Battle, unit: usize, ratio: f64, cap_ratio: f64) {
    let actor = &battle.actors()[unit];
    if !actor.alive || actor.hidden || ratio <= 0. {
        return;
    }
    let cap = actor.max_hp() * cap_ratio;
    let held = actor.buffs().iter().find(|buff| buff.key == BARRIER);
    let have = held.map_or(0., |buff| buff.absorption());
    if cap <= have + 1e-9 {
        return;
    }
    let mut buff = held
        .cloned()
        .unwrap_or_else(|| Buff::new(BARRIER, Value::Null));
    let scale = if actor.active && actor.skill_definition().is_some_and(|k| k.id == S2) {
        1. + actor
            .unit_config::<Judgment>()
            .map_or(0., |c| c.shield_scale)
    } else {
        1.
    };
    buff.set_absorption(cap.min(have + actor.max_hp() * ratio * scale));
    buff.injury.priority = -1000; // absorbs after ordinary listeners have run
    buff.injury.keep_empty_shield = true;
    battle.actor_mut(unit).put(buff);
}

// Thorns check the barrier before this hit can use it up.
fn thorns(battle: &mut Battle, unit: usize, _: &Buff, damage: &DamageEvent, _: f64, _: bool) {
    let Some(source) = damage.source else { return };
    let victim = &battle.actors()[unit];
    let enemy = &battle.actors()[source];
    let Some(config) = victim.unit_config::<Judgment>() else {
        return;
    };
    if !victim.alive
        || !enemy.is_enemy()
        || !enemy.alive
        || damage.kind == DamageType::Element
        || damage.tags.contains(&"hpLoss")
        || !victim
            .buffs()
            .iter()
            .any(|buff| buff.key == BARRIER && buff.absorption() > 1e-9)
    {
        return;
    }
    let amount = victim.attack() * config.thorn_scale * victim.mul(Attr::AtkScaleMul);
    let mut reflection = DamageEvent::classified(
        Some(unit), DamageType::Arts, amount,
        DamagePath::NotApplicable,
        AttackType::Normal,
    );
    reflection.ignore_select = true;
    reflection.tags = vec!["talent", "counter", "judge:thorns"];
    battle.deal_damage(source, reflection);
}

fn protect(battle: &mut Battle, unit: usize) {
    let actor = &battle.actors()[unit];
    if let Some(c) = actor.unit_config::<Judgment>().filter(|c| c.protect > 0.) {
        let value = c.protect;
        battle.apply_strongest(
            unit,
            PROTECT,
            actor.time_left().max(0.05),
            value,
            json!({"physTakenMul": 1. - value, "artsTakenMul": 1. - value}),
            Some(unit),
        );
    }
}

fn atonement(battle: &mut Battle, unit: usize) {
    let dt = battle.dt();
    protect(battle, unit);
    let state = battle
        .actor_mut(unit)
        .content_mut()
        .get_or_default::<State>();
    if !state.next_pulse.advance(dt, Cadence::new(S2_EVERY, First::After(S2_FIRST))) || !battle.actors()[unit].is_alive() {
        return;
    }
    let actor = &battle.actors()[unit];
    let Some(c) = actor.unit_config::<Judgment>() else {
        return;
    };
    let amount = actor.attack() * c.atonement * actor.mul(Attr::AtkScaleMul);
    for target in battle.grid_targets(unit, c.area.as_deref().unwrap_or(X4), true) {
        if battle.actors()[target].is_alive() {
            let mut hit = DamageEvent::classified(
                Some(unit), DamageType::Arts, amount,
                DamagePath::NotApplicable,
                AttackType::Normal,
            );
            hit.is_skill = true;
            hit.tags = vec!["skill", "judge:atonement"];
            battle.deal_damage(target, hit);
        }
    }
}

fn check_alone(battle: &mut Battle, unit: usize) {
    let actor = &battle.actors()[unit];
    let Some(c) = actor
        .unit_config::<Judgment>()
        .filter(|c| c.alone_atk != 0. || c.alone_def != 0.)
    else {
        return;
    };
    let (r, col) = actor.tile();
    let alone = actor.is_alive()
        && !actor.is_hidden()
        && !battle.actors().iter().any(|a| {
            let (ar, ac) = a.tile();
            a.is_operator()
                && a.is_alive()
                && !a.is_hidden()
                && (ar - r).abs().max((ac - col).abs()) == 1
        });
    let has = actor.buffs().iter().any(|buff| buff.key == ALONE);
    if alone && !has {
        let buff = Buff::new(ALONE, json!({"atkPct": c.alone_atk, "defPct": c.alone_def}));
        battle.actor_mut(unit).put(buff);
    } else if !alone && has {
        battle.actor_mut(unit).remove(ALONE);
    }
}

fn install_thorns(battle: &mut Battle, unit: usize) {
    if let Some(seq) = battle.actors()[unit]
        .buffs()
        .iter()
        .find(|buff| buff.key == THORNS && buff.injury.observe.is_none())
        .map(|buff| buff.seq)
    {
        let mut buff = Buff::new(THORNS, Value::Null);
        buff.seq = seq;
        buff.persist = true;
        buff.injury.observe = Some(thorns);
        battle.actor_mut(unit).put(buff);
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    // The opening actors take the talent here, before their owned kit hooks are installed.
    hooks.on_roster_setup.on(0, false, |battle| {
        for unit in battle.initial_roster() {
            install_thorns(battle, unit);
        }
    });
    // The kit's deploy listener runs before the bond listeners.
    hooks.on_deploy.on(1, false, |battle, unit, _| {
        if let Some(c) = battle.actors()[unit].unit_config::<Judgment>() {
            gain(battle, unit, c.born, c.cap);
        }
    });
    hooks
        .on_deploy
        .on(0, false, |battle, unit, _| check_alone(battle, unit));
    hooks.on_kill_victim.on(0, false, |battle, killer, victim| {
        if let Some(unit) = killer
            && battle.actors()[victim].is_enemy()
            && let Some(c) = battle.actors()[unit].unit_config::<Judgment>()
        {
            gain(battle, unit, c.kill, c.cap);
        }
    });
    hooks.on_battle_start.on(0, false, |battle| {
        for unit in battle.initial_roster() {
            check_alone(battle, unit);
        }
    });
    on_kit_tick::<Judgment>(hooks, |battle, _, slots| {
        for &unit in slots {
            check_alone(battle, unit);
            let actor = battle.actor_mut(unit);
            if actor.unit_config::<Judgment>().is_some()
                && let Some(k) = actor.skill_definition().filter(|k| k.id == S1)
            {
                let full = actor.is_alive()
                    && !actor.is_hidden()
                    && k.charges > 1
                    && actor.charges() >= k.charges;
                let state = actor.content_mut().get_or_default::<State>();
                let entered = full && !state.full;
                state.full = full;
                if entered {
                    actor.reset_attack_cooldown();
                }
            }
        }
    });
    hooks.on_skill_open.on(0, false, |battle, unit, k| {
        let actor = battle.actor_mut(unit);
        let Some(c) = actor.unit_config::<Judgment>() else {
            return;
        };
        match k.id.as_str() {
            S1 => {
                let scale = c.charged_atk;
                let charged = actor.charged_cast();
                actor.content_mut().get_or_default::<State>().charged = charged;
                if charged {
                    actor.put(Buff::new(CHARGED, json!({"atkScaleMul": scale})));
                }
            }
            S2 => {
                actor.content_mut().get_or_default::<State>().next_pulse.reset();
                protect(battle, unit);
            }
            S3 => {
                let (ratio, cap) = (c.skill, c.cap);
                gain(battle, unit, ratio, cap);
            }
            _ => {}
        }
    });
    hooks.on_skill_tick.on_kit::<Judgment>(|battle, unit, k| {
        if k.id == S2 && battle.actors()[unit].unit_config::<Judgment>().is_some() {
            atonement(battle, unit);
        }
    });
    hooks
        .on_attack_buffs
        .on(0, false, |battle, unit, target, impact| {
            let actor = &battle.actors()[unit];
            let Some(c) = actor.unit_config::<Judgment>() else {
                return;
            };
            if !impact.is_skill()
                || !actor.skill_definition().is_some_and(|k| k.id == S1)
                || !battle.actors()[target].is_alive()
            {
                return;
            }
            let scale = c.gavel;
            if actor.content().get::<State>().is_some_and(|s| s.charged) {
                battle.status(unit, target, Status::Stun, c.stun);
            }
            if battle.actors()[target].is_alive() {
                let actor = &battle.actors()[unit];
                let amount = actor.attack() * scale * actor.mul(Attr::AtkScaleMul);
                let mut hit = DamageEvent::classified(
                    Some(unit), DamageType::Arts, amount,
                    DamagePath::NotApplicable,
                    AttackType::Normal,
                );
                hit.is_skill = true;
                hit.tags = vec!["skill", "judge:gavel"];
                battle.deal_damage(target, hit);
            }
        });
    hooks.on_before_skill_cleanup.on(0, false, |battle, unit| {
        let actor = battle.actor_mut(unit);
        if actor.unit_config::<Judgment>().is_none() {
            return;
        }
        match actor.skill_definition().map(|k| k.id.as_str()) {
            Some(S1) => {
                actor.content_mut().get_or_default::<State>().charged = false;
                actor.remove(CHARGED);
            }
            Some(S2)
                if actor
                    .buffs()
                    .iter()
                    .any(|b| b.key == PROTECT && b.source == Some(unit)) =>
            {
                actor.remove(PROTECT);
            }
            _ => {}
        }
    });
    hooks.on_damage_hit.to_kit::<Judgment>(0, false, |battle, unit, damage| {
        if let Some(c) = battle.actors()[unit].unit_config::<Judgment>()
            && damage
                .source
                .is_some_and(|source| battle.actors()[source].blocker() == Some(unit))
        {
            damage.multiplier *= c.blocked_damage;
        }
    });
}
