use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackCast, AttackType, Attr, Battle, Buff, DamageEvent, Flag, Landing, Payload,
};
use simcore_engine::math::hypot;
use std::collections::HashMap;

pub(super) const SKILLS: &[&str] = &["skchr_veen_1", "skchr_veen_2", "skchr_veen_3"];
const STACK: &str = "veen:s2stack";

#[derive(Clone, Copy, Debug)]
struct Veen {
    skill: usize,
    merge: usize,
    merged_cap: usize,
    merged_atk: f64,
    unmerged_aspd: f64,
    stored_aspd: f64,
    war_time: f64,
    war_damage: f64,
    war_cap: usize,
    stack_atk: f64,
    stack_aspd: f64,
    stack_cap: usize,
    ammo_main: f64,
    bounce: f64,
    delay: f64,
}

#[derive(Clone, Copy, Debug)]
struct Bolt {
    atk: f64,
    scale: f64,
    marks: usize,
}

#[derive(Default, Debug)]
struct Energy {
    stored: usize,
    merged: usize,
    stacks: usize,
    ammo_cost: usize,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let skill = skill_index(SKILLS, &k.id).ok_or_else(|| format!("unknown kit skill {}", k.id))?;
    let b = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let merge = n(tb, "merge_cnt", 3.).max(1.) as usize;
    u.profile.hits = 0;
    u.store_energy = Some(store);
    u.install_owned_hooks = Some(install_owned);
    u.attack_condition = Some(attack_allowed);
    match skill {
        0 => {
            k.rule = SkillTrigger::SpFull;
            push_mod(&mut k.mods, "aspd", n(b, "attack_speed", 0.));
        }
        1 => bat_layered(&d["skill"], &mut k.mods, bat_mod(n(b, "base_attack_time", 0.), u.stats.bat, false)),
        _ => {
            k.kind = SkillKind::Ammo;
            k.ammo = n(b, "attack@trigger_time", 1.).max(1.) as usize;
            k.duration = 0.;
            push_mod(&mut k.mods, "aspd", n(b, "attack_speed", 0.));
        }
    }
    u.kit_config = Some(std::sync::Arc::new(Veen {
        skill,
        merge,
        merged_cap: (n(tb, "times", 9.).max(0.) as usize / merge).max(1),
        merged_atk: n(t0, "atk", 0.),
        unmerged_aspd: n(t0, "attack_speed", 0.),
        stored_aspd: n(&d["moduleTalents"], "attack_speed", 0.),
        war_time: n(t1, "attack@duration", 0.),
        war_damage: n(t1, "attack@value", 0.),
        war_cap: n(t1, "attack@max_stack_cnt", 1.).max(1.) as usize,
        stack_atk: n(b, "attack@veen_s_2_buff[stack].atk", 0.),
        stack_aspd: n(b, "attack@veen_s_2_buff[stack].attack_speed", 0.),
        stack_cap: n(b, "attack@veen_s_2_buff[stack].max_stack_cnt", 0.).max(0.) as usize,
        ammo_main: n(b, "attack@base_atk_scale", 1.),
        bounce: n(b, "attack@bounce_atk_scale", 1.),
        delay: n(b, "attack@delay", 0.),
    }));
    Ok(())
}

fn attack_allowed(b: &Battle, i: usize, check: AttackCheck) -> bool {
    match check {
        AttackCheck::Ready => b
            .attack_candidates(i, None)
            .into_iter()
            .any(|j| attack_allowed(b, i, AttackCheck::LockedTarget(j))),
        AttackCheck::LockedTarget(j) => !b.actors()[j]
            .buffs()
            .iter()
            .any(|buff| buff.source == Some(i) && buff.key.starts_with("veen:war:")),
        _ => true,
    }
}

fn store(b: &mut Battle, i: usize) -> bool {
    let a = b.actor_mut(i);
    let c = *a.unit_config::<Veen>().unwrap();
    let state = a.content_mut().get_or_default::<Energy>();
    if state.merged >= c.merged_cap {
        return false;
    }
    state.stored += 1;
    if state.stored >= c.merge {
        state.stored -= c.merge;
        state.merged += 1;
    }
    true
}

fn update_talents(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    let Some(c) = a.unit_config::<Veen>().copied() else {
        return;
    };
    let state = a.content_mut().get_or_default::<Energy>();
    let (stored, merged) = (state.stored, state.merged);
    for (key, modifier, value, want) in [
        ("talent:veen:merged", "atkPct", c.merged_atk, merged > 0),
        ("talent:veen:unmerged", "aspd", c.unmerged_aspd, merged == 0),
        (
            "trait:veen:stored",
            "aspd",
            c.stored_aspd,
            stored + merged > 0,
        ),
    ] {
        if value == 0. {
            continue;
        }
        let active = a.alive && !a.hidden && want;
        let present = a.buffs.iter().any(|f| f.key == key);
        if active && !present {
            a.put(Buff::new(key, json!({(modifier): value})));
        } else if !active && present {
            a.remove(key);
        }
    }
}

fn add_stacks(b: &mut Battle, i: usize, c: Veen, count: usize) {
    let a = b.actor_mut(i);
    if c.skill != 1 || !a.active || c.stack_cap == 0 {
        return;
    }
    let s = a.content_mut().get_or_default::<Energy>();
    s.stacks = (s.stacks + count).min(c.stack_cap);
    let count = s.stacks as f64;
    a.put(Buff::new(
        STACK,
        json!({"atkPct": c.stack_atk * count, "aspd": c.stack_aspd * count}),
    ));
}

fn release(b: &mut Battle, i: usize, targets: &[usize], c: Veen) {
    let a = b.actor_mut(i);
    let ammo_skill = c.skill == 2 && a.active;
    let state = a.content_mut().get_or_default::<Energy>();
    let stored = std::mem::take(&mut state.stored);
    let merged = std::mem::take(&mut state.merged);
    let bounces = usize::from(ammo_skill) * (stored + merged * c.merge);
    state.ammo_cost = bounces;
    let mut pre = Vec::new();
    let mut post = Vec::new();
    for _ in 0..merged {
        if !ammo_skill {
            pre.push(Bolt {
                atk: b.actors()[i].attack(),
                scale: c.merge as f64,
                marks: c.merge,
            });
        }
        add_stacks(b, i, c, c.merge);
    }
    let a = &b.actors()[i];
    let scale_at_release = a.mul(Attr::AtkScaleMul);
    let main = Bolt {
        atk: a.attack(),
        scale: if ammo_skill { c.ammo_main } else { 1. },
        marks: 1,
    };
    add_stacks(b, i, c, 1);
    for _ in 0..stored {
        if !ammo_skill {
            post.push(Bolt {
                atk: b.actors()[i].attack(),
                scale: 1.,
                marks: 1,
            });
        }
        add_stacks(b, i, c, 1);
    }
    for (idx, &j) in targets.iter().enumerate() {
        let pre = std::mem::take(&mut pre);
        let post = std::mem::take(&mut post);
        let left = if idx == 0 { bounces } else { 0 };
        b.on_shot_hit(i, j, move |b, landing| {
            let Some(j) = landing.main_target() else { return };
            for bolt in pre {
                if !b.actors()[j].alive { return }
                hit(b, landing, j, bolt, c);
            }
            if !b.actors()[j].alive { return }
            hit(b, landing, j, main, c);
            if left > 0 {
                let chain = Chain {
                    shot: landing.payload(),
                    attack: landing.attack(),
                    left,
                    hits: HashMap::from([(j, 1)]),
                    atk: main.atk * scale_at_release,
                    delay: c.delay,
                };
                bounce(b, j, landing.point, chain, c);
            }
            for bolt in post {
                if !b.actors()[j].alive { return }
                hit(b, landing, j, bolt, c);
            }
        });
    }
}

fn war_tick(b: &mut Battle, j: usize, buff: &Buff) {
    let amount = buff.ticker.unwrap().data * buff.stacks as f64;
    let mut d = DamageEvent::classified(
        buff.source, DamageType::Arts, amount,
        DamagePath::NotApplicable,
        AttackType::Normal,
    );
    d.tags = vec!["talent", "dot", "veenWar"];
    b.deal_damage(j, d);
}

fn mark(b: &mut Battle, i: usize, j: usize, count: usize, c: Veen) {
    let a = b.actor_mut(j);
    if !a.alive || c.war_damage <= 0. || c.war_time <= 0. {
        return;
    }
    let key = format!("veen:war:{}", i + 1);
    if let Some(mut buff) = a.buffs().iter().find(|bf| bf.key == key).cloned() {
        buff.left = c.war_time;
        buff.stacks = (buff.stacks + count).min(c.war_cap);
        a.put(buff);
        return;
    }
    let mut buff = Buff::new(&key, Value::Null);
    buff.left = c.war_time;
    buff.stacks = count.min(c.war_cap);
    buff.source = Some(i);
    buff.ticker = Some(Cadence::delayed(1.).ticker(c.war_damage, war_tick));
    a.put(buff);
}

fn hit(b: &mut Battle, landing: Landing, j: usize, bolt: Bolt, c: Veen) {
    let scale = landing.source(b).map_or(1., |i| b.actors()[i].mul(Attr::AtkScaleMul));
    let mut d = landing.attack().bind(landing.payload().hit(
        b, DamageType::Arts, bolt.atk * bolt.scale * scale, DamagePath::Ranged, AttackType::Normal,
    ));
    d.is_skill = landing.is_skill();
    d.tags.push("veen");
    b.deal_damage(j, d);
    if let Some(i) = landing.source(b) {
        mark(b, i, j, bolt.marks, c);
    }
}

#[derive(Clone, Debug)]
struct Chain {
    shot: Payload,
    attack: AttackCast,
    left: usize,
    hits: HashMap<usize, usize>,
    atk: f64,
    delay: f64,
}

fn bounce(b: &mut Battle, from: usize, at: (f64, f64), mut chain: Chain, c: Veen) {
    if chain.left == 0 {
        return;
    }
    chain.left -= 1;
    let mut near: Vec<_> = b
        .foes_overlapping_circle(at, 1.7) // Check the trigger, then sort by centre.
        .into_iter()
        .filter(|&j| !b.actors()[j].flag(Flag::Sleep))
        .map(|j| {
            let a = &b.actors()[j];
            let distance = hypot(a.x - at.0, a.y - at.1);
            (j, chain.hits.get(&j).copied().unwrap_or(0), distance, a.deployment())
        })
        .collect();
    if near.len() > 1 {
        near.retain(|near| near.0 != from);
    }
    let next = near.into_iter().min_by(|a, b| {
        a.1.cmp(&b.1).then_with(|| {
            if (a.2 - b.2).abs() <= 1e-9 {
                a.3.cmp(&b.3)
            } else {
                a.2.total_cmp(&b.2)
            }
        })
    });
    let Some((j, _, _, _)) = next else { return };
    b.after_effect(chain.delay, false, move |b| {
        chain.shot.fly_from(b, at, j, 6., true, move |b, target, x, y| {
            let mut chain = chain.clone();
            if let Some(j) = target {
                let mut d = chain.attack.bind(chain.shot.value_hit(
                    b, DamageType::Arts, chain.atk * c.bounce, DamagePath::NotApplicable, AttackType::Normal,
                ));
                d.tags = vec!["veen", "veenBounce"];
                b.deal_damage(j, d);
                if let Some(i) = chain.shot.source(b) {
                    mark(b, i, j, 1, c);
                }
                *chain.hits.entry(j).or_default() += 1;
            }
            bounce(b, j, (x, y), chain, c);
        });
    });
}

fn install_owned(b: &mut Battle, unit: usize) {
    let h = b.hooks_mut();
    h.on_death.on_owned(unit, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            let key = format!("veen:war:{}", i + 1);
            for actor in b.actors_mut() {
                actor.remove(&key);
            }
        }
    });
    h.on_tick.on_owned(unit, 0, false, |b, _| {
        update_talents(b, b.hook_owner().unwrap())
    });
    // The locked targets are kept until the attack, and chosen again only if one may no longer be attacked.
    h.on_before_attack
        .on_owned(unit, 0, false, |b, i, targets, _, profile| {
            let legal = |j| attack_allowed(b, i, AttackCheck::LockedTarget(j));
            if b.hook_owner() != Some(i) || targets.iter().copied().all(legal) {
                return;
            }
            let mut available = b.attack_candidates(i, profile.priority);
            available.retain(|&j| legal(j));
            available.truncate(targets.len().max(1));
            *targets = available;
        });
}

pub(super) fn install(h: &mut Hooks) {
    // The talent buff goes on before the bond aura.
    h.on_battle_start.on(1, false, |b| {
        for i in b.initial_roster() {
            update_talents(b, i);
        }
    });
    h.on_deploy.on(1, false, |b, i, _| {
        if b.actors()[i].unit_config::<Veen>().is_some() {
            b.actor_mut(i).content_mut().insert(Energy::default());
            update_talents(b, i);
        }
    });
    h.on_skill_open.on(0, false, |b, i, k| {
        if k.id == SKILLS[1] {
            let a = b.actor_mut(i);
            a.content_mut().get_or_default::<Energy>().stacks = 0;
            a.remove(STACK);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i]
            .unit_config::<Veen>()
            .is_some_and(|c| c.skill == 1)
        {
            b.actor_mut(i).remove(STACK);
        }
    });
    h.on_attack.on(0, false, |b, i, targets, _, _| {
        if let Some(c) = b.actors()[i].unit_config::<Veen>().copied() {
            release(b, i, targets, c);
        }
    });
    h.on_skill_ammo_cost.on(0, false, |b, i, cost| {
        if b.actors()[i]
            .unit_config::<Veen>()
            .is_some_and(|c| c.skill == 2)
        {
            *cost =
                std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<Energy>().ammo_cost);
        }
    });
}
