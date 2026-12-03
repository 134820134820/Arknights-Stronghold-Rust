use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackType, Attr, Battle, Buff, BuffTicker, DT, DamageEvent, Flag, SkillActivation,
    SpGainOptions, SpSource, StatusEvent,
};
use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
};

const S1: &str = "skchr_tocka_1";
const S3: &str = "skchr_tocka_3";
pub(super) const SKILLS: &[&str] = &[S1, S3];
const BARRIER: &str = "tocka:s1:barrier";
const SNOW_READY: &str = "tocka:snow";
const SHOT_MAX_AGE: f64 = 10.;

#[derive(Clone, Copy, Debug)]
struct Tocka {
    s1: Option<ShieldSkill>,
    skill_scale: f64,
    stun: f64,
    bonus_atk: f64,
    decay: f64,
    bonus_duration: f64,
    bonus_sp: f64,
    talent_sp: f64,
    talent_heal: f64,
    snow_radius: f64,
    weaken: f64,
    snow_duration: f64,
    dot_scale: f64,
}

#[derive(Clone, Copy, Debug)]
struct ShieldSkill {
    scale: f64,
    duration: f64,
    stun: f64,
    targets: usize,
}

#[derive(Debug, Default)]
struct AutoCastAt(Option<f64>);

#[derive(Debug, Default)]
struct State {
    elapsed: f64,
    shots: HashMap<usize, VecDeque<(f64, bool)>>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let night = &d["namedTalents"][0]["bb"];
    let snow = &d["namedTalents"][1]["bb"];
    let s1 = (skill.id == S1).then(|| ShieldSkill {
        scale: n(bb, "shield_atk_scale", 0.),
        duration: n(bb, "shield_time", 0.),
        stun: n(bb, "stun", 0.),
        targets: n(bb, "max_target", 1.).floor().max(1.) as usize,
    });
    let config = Tocka {
        s1,
        skill_scale: n(bb, "attack@atk_scale", 1.),
        stun: n(bb, "attack@stun", 0.),
        bonus_atk: n(bb, "bonus_init_atk", 0.),
        decay: n(bb, "bonus_atk_dec_per_sec", 0.),
        bonus_duration: n(bb, "bonus_duration", 0.),
        bonus_sp: n(bb, "bonus_sp", 0.),
        talent_sp: n(night, "sp", 0.),
        talent_heal: n(night, "heal_scale", 0.),
        snow_radius: n(snow, "attack@projectile_range", 0.),
        weaken: n(snow, "attack@t2_atk", 0.).abs(),
        snow_duration: n(snow, "attack@t2_buff_duration", 0.),
        dot_scale: n(snow, "attack@t2_magic_atk_scale", 0.),
    };
    if s1.is_some() {
        skill.kind = if skill.charges > 1 {
            SkillKind::Charges
        } else {
            SkillKind::Instant
        };
        skill.rule = SkillTrigger::Never;
        skill.attack = Default::default();
    } else {
        skill.kind = SkillKind::Duration;
        skill.max_targets = Some(n(bb, "attack@max_target", 1.).floor().max(1.) as usize);
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(config.skill_scale);
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
    }
    unit.kit_config = Some(Rc::new(config));
    Ok(())
}

fn up(actor: &Actor) -> bool {
    actor.is_alive() && !actor.is_hidden()
}

fn effect_key(i: usize) -> String {
    format!("tocka:s3:{}", i + 1)
}

fn s1_picks(b: &Battle, i: usize) -> Vec<usize> {
    let key = format!("tocka:s1:{}", i + 1);
    let mut picks: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|&(j, a)| {
            a.is_operator()
                && up(a)
                && (j == i || !a.flag(Flag::Isolated))
                && b.range_tiles_of(i).any(|tile| tile == a.tile())
                && !a.buffs().iter().any(|buff| buff.key == key)
        })
        .map(|(j, _)| j)
        .collect();
    picks.sort_by(|&j, &k| {
        let (a, d) = (&b.actors()[j], &b.actors()[k]);
        a.hp_ratio()
            .total_cmp(&d.hp_ratio())
            .then(d.aggro_order().cmp(&a.aggro_order()))
            .then(k.cmp(&j))
    });
    picks
}

fn decay_barrier(b: &mut Battle, holder: usize, buff: &Buff) {
    let Some(ticker) = buff.ticker else { return };
    let amount = (buff.absorption() - ticker.data).max(0.);
    if amount <= 1e-9 {
        b.actor_mut(holder).remove_by_seq(buff.seq);
    } else {
        let mut updated = buff.clone();
        updated.set_absorption(amount);
        b.actor_mut(holder).put(updated);
    }
}

fn barrier(b: &mut Battle, i: usize, holder: usize, s1: ShieldSkill) {
    let old = b.actors()[holder]
        .buffs()
        .iter()
        .find(|buff| buff.key == BARRIER)
        .map_or(0., Buff::absorption);
    let capacity = (b.actors()[i].attack() * s1.scale).max(old);
    b.actor_mut(holder).remove(BARRIER);
    if capacity > 0. {
        let mut buff = Buff::new(BARRIER, Value::Null);
        buff.source = Some(i);
        buff.set_absorption(capacity);
        if s1.duration > 0. {
            buff.left = s1.duration;
            buff.ticker = Some(BuffTicker {
                interval: 1.,
                acc: 0.,
                data: capacity / s1.duration,
                tick: decay_barrier,
            });
        }
        b.actor_mut(holder).put(buff);
    }
}

fn observe_s1(b: &mut Battle, holder: usize, buff: &Buff, hit: &DamageEvent, _: f64, _: bool) {
    if hit.kind == DamageType::Elemental || !b.actors()[holder].is_alive() {
        return;
    }
    let Some(i) = buff.source else { return };
    let Some(c) = b.actors()[i].unit_config::<Tocka>().copied() else {
        return;
    };
    let Some(s1) = c.s1 else { return };
    b.actor_mut(holder).remove_by_seq(buff.seq);
    barrier(b, i, holder, s1);
    if let Some(attacker) = hit
        .source
        .filter(|&j| b.actors()[j].is_alive() && b.actors()[j].is_enemy())
    {
        b.status(i, attacker, Status::Stun, s1.stun);
    }
    night(b, i, c);
}

fn held_effect(b: &Battle, i: usize) -> Option<usize> {
    let key = effect_key(i);
    b.actors()
        .iter()
        .position(|a| up(a) && a.buffs().iter().any(|f| f.key == key))
}

fn by_ratio(b: &Battle, i: usize, holder: Option<usize>) -> Option<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|&(j, a)| {
            j != i
                && Some(j) != holder
                && a.is_operator()
                && up(a)
                && !a.flag(Flag::Isolated)
                && b.range_tiles_of(i).any(|tile| tile == a.tile())
        })
        .max_by(|&(j, a), &(k, d)| {
            a.skill_point_ratio()
                .total_cmp(&d.skill_point_ratio())
                .then(a.aggro_order().cmp(&d.aggro_order()))
                .then(j.cmp(&k))
        })
        .map(|(j, _)| j)
}

fn place(b: &mut Battle, i: usize, holder: usize, applied: bool, s1: bool) {
    let key = if s1 {
        format!("tocka:s1:{}", i + 1)
    } else {
        effect_key(i)
    };
    let mut held = Buff::new(&key, Value::Null);
    if s1 {
        held.injury.observe = Some(observe_s1);
    }
    held.source = Some(i);
    b.actor_mut(holder).put(held);
    if applied && up(&b.actors()[i]) {
        b.actor_mut(i).put(Buff::new(SNOW_READY, Value::Null));
    }
}

fn decay_atk(b: &mut Battle, holder: usize, held: &Buff) {
    let Some(ticker) = held.ticker else { return };
    let value = (n(held.mods(), "atkPct", 0.) - ticker.data).max(0.);
    let mut buff = Buff::new(&held.key, json!({"atkPct": value}));
    buff.source = held.source;
    buff.left = held.left;
    buff.seq = held.seq;
    buff.ticker = held.ticker;
    b.actor_mut(holder).put(buff);
}

fn decaying_atk(b: &mut Battle, i: usize, holder: usize, c: Tocka) {
    if c.bonus_atk <= 0. || c.bonus_duration <= 0. {
        return;
    }
    let mut buff = Buff::new(
        &format!("tocka:s3:atk:{}", i + 1),
        json!({"atkPct":c.bonus_atk}),
    );
    buff.source = Some(i);
    buff.left = c.bonus_duration;
    buff.ticker = Some(BuffTicker {
        interval: 1.,
        acc: 0.,
        data: c.decay,
        tick: decay_atk,
    });
    b.actor_mut(holder).put(buff);
}

fn night(b: &mut Battle, i: usize, c: Tocka) {
    if !up(&b.actors()[i]) {
        return;
    }
    b.gain_skill_points(i, c.talent_sp, SpSource::Talent, SpGainOptions::default());
    let target = b
        .injured_allies_in_range(i)
        .into_iter()
        .filter(|&j| b.actors()[j].is_operator() && (j == i || !b.actors()[j].flag(Flag::Isolated)))
        .min_by(|&j, &k| {
            let (a, d) = (&b.actors()[j], &b.actors()[k]);
            a.hp_ratio()
                .total_cmp(&d.hp_ratio())
                .then(d.aggro_order().cmp(&a.aggro_order()))
                .then(k.cmp(&j))
        });
    if let Some(j) = target.filter(|_| c.talent_heal > 0.) {
        b.heal(i, j, b.actors()[i].attack() * c.talent_heal, false);
    }
}

fn fire(b: &mut Battle, i: usize, holder: usize, c: Tocka) {
    b.actor_mut(holder).remove(&effect_key(i));
    decaying_atk(b, i, holder, c);
    if up(&b.actors()[i]) {
        decaying_atk(b, i, i, c);
        if let Some(j) = by_ratio(b, i, Some(holder)) {
            place(b, i, j, false, false);
        }
    }
    night(b, i, c);
}

fn snow_damage(b: &mut Battle, target: usize, buff: &Buff) {
    let (Some(i), Some(ticker)) = (buff.source, buff.ticker) else {
        return;
    };
    let mut damage = DamageEvent::new(
        Some(i),
        DamageType::Arts,
        b.actors()[i].attack() * ticker.data,
    );
    damage.attack_type = AttackType::Buff;
    damage.can_dodge = false;
    damage.tags = vec!["talent", "dot", "tocka:snow"];
    b.deal_damage(target, damage);
}

fn snow_burst(
    b: &mut Battle,
    i: usize,
    main: usize,
    skill: bool,
    attack_id: Option<u32>,
    c: Tocka,
) {
    let mut hit = Vec::new();
    if b.actors()[main].is_alive() {
        hit.push(main);
    }
    if c.snow_radius > 0. {
        let source = &b.actors()[i];
        let scale = if skill { c.skill_scale } else { 1. } * source.mul(Attr::AtkScaleMul);
        let pos = b.actors()[main].position();
        for target in b
            .centre_foes_in_radius(pos, c.snow_radius)
            .into_iter()
            .filter(|&j| j != main)
        {
            if b.actors()[target].stealthed() {
                continue;
            }
            let amount = b.actors()[i].attack() * scale;
            let mut damage = DamageEvent::new(Some(i), DamageType::Phys, amount);
            damage.attack_type = AttackType::Splash;
            damage.source_attack = attack_id;
            damage.is_attack = true;
            damage.is_skill = skill;
            damage.tags = vec!["talent", "tocka:snow"];
            b.deal_damage(target, damage);
            if b.actors()[target].is_alive() {
                hit.push(target);
            }
        }
    }
    for target in hit {
        if c.weaken > 0. && c.snow_duration > 0. {
            let mut weaken = StatusEvent::new(Status::Weaken, c.snow_duration);
            weaken.value = Some(c.weaken);
            b.apply_status(Some(i), target, weaken);
        }
        if b.actors()[target].is_alive() && c.dot_scale > 0. && c.snow_duration > 0. {
            let mut buff = Buff::new(&format!("tocka:snow:{}", i + 1), Value::Null);
            buff.source = Some(i);
            buff.left = c.snow_duration;
            buff.ticker = Some(BuffTicker {
                interval: 1.,
                acc: 0.,
                data: c.dot_scale,
                tick: snow_damage,
            });
            b.actor_mut(target).put(buff);
        }
        if skill && target != main && c.stun > 0. {
            b.status(i, target, Status::Stun, c.stun);
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(cast) = b.actor_mut(i).content_mut().get_mut::<AutoCastAt>() {
            cast.0 = None;
        }
    });
    on_kit_tick::<Tocka>(h, |b, now| {
        for i in 0..b.actors().len() {
            let a = &b.actors()[i];
            if a.unit_config::<Tocka>().is_some_and(|c| c.s1.is_some())
                && a.can_act()
                && b.auto_skill_ready(i)
                && !a
                    .content()
                    .get::<AutoCastAt>()
                    .and_then(|cast| cast.0)
                    .is_some_and(|at| now < at - 1e-9)
                && !s1_picks(b, i).is_empty()
                && b.activate_ready_skill(i, SkillActivation::Explicit)
            {
                let a = b.actor_mut(i);
                let next = now + a.interval();
                a.content_mut().get_or_default::<AutoCastAt>().0 = Some(next);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        let Some(c) = b.actors()[i].unit_config::<Tocka>().copied() else {
            return;
        };
        if let Some(s1) = c.s1 {
            for holder in s1_picks(b, i).into_iter().take(s1.targets) {
                place(b, i, holder, true, true);
            }
            return;
        }
        if skill.id != S3 {
            return;
        }
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<State>()
            .elapsed = 0.;
        if let Some(holder) = held_effect(b, i) {
            fire(b, i, holder, c);
        } else if let Some(holder) = by_ratio(b, i, None) {
            place(b, i, holder, true, false);
        }
    });
    h.install_unit.on(0, false, |b, i| {
        // installShared registers once, at the first Tocka's position in kit order.
        if b.actors()[i].unit_config::<Tocka>().is_some()
            && !b.actors()[..i]
                .iter()
                .any(|a| a.unit_config::<Tocka>().is_some())
        {
            b.hooks_mut().on_skill_start.on(1, false, |b, holder, _| {
                // A transfer may affect a future start only.
                let effects: Vec<_> = b.actors()[holder]
                    .buffs()
                    .iter()
                    .filter_map(|buff| {
                        let i = buff.source?;
                        let c = b.actors()[i].unit_config::<Tocka>().copied()?;
                        (buff.key == effect_key(i)).then_some((i, c))
                    })
                    .collect();
                for (i, c) in effects {
                    if b.actors()[holder]
                        .buffs()
                        .iter()
                        .any(|buff| buff.key == effect_key(i))
                    {
                        fire(b, i, holder, c);
                    }
                }
            });
        }
    });
    h.on_skill_tick.on_kit::<Tocka>(|b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Tocka>().copied() else {
            return;
        };
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        state.elapsed += DT;
        if state.elapsed >= 1. - 1e-9 {
            state.elapsed -= 1.;
            if let Some(holder) = held_effect(b, i) {
                b.gain_skill_points(
                    holder,
                    c.bonus_sp,
                    SpSource::Skill,
                    SpGainOptions::default(),
                );
            }
        }
    });
    h.on_attack.on(0, false, |b, i, targets, _, _| {
        if targets.is_empty() || b.actors()[i].unit_config::<Tocka>().is_none() {
            return;
        }
        let now = b.time();
        let a = b.actor_mut(i);
        let armed = a.buffs().iter().any(|buff| buff.key == SNOW_READY);
        if armed {
            a.remove(SNOW_READY);
        }
        let shots = &mut a.content_mut().get_or_default::<State>().shots;
        for &target in targets {
            shots.entry(target).or_default().push_back((now, armed));
        }
    });
    h.on_main_attack_hit.on(0, false, |b, i, target, impact| {
        let Some(c) = b.actors()[i].unit_config::<Tocka>().copied() else {
            return;
        };
        let skill = impact.is_skill();
        if skill && b.actors()[target].is_alive() && c.stun > 0. {
            b.status(i, target, Status::Stun, c.stun);
        }
        let now = b.time();
        let shots = &mut b.actor_mut(i).content_mut().get_or_default::<State>().shots;
        let Some(queue) = shots.get_mut(&target) else {
            return;
        };
        while queue
            .front()
            .is_some_and(|(sent, _)| *sent < now - SHOT_MAX_AGE)
        {
            queue.pop_front();
        }
        let armed = queue.pop_front().is_some_and(|(_, armed)| armed);
        if queue.is_empty() {
            shots.remove(&target);
        }
        if armed {
            snow_burst(b, i, target, skill, impact.source_attack(), c);
        }
    });
    h.on_death_context.on(0, false, |b, target, _, _, _| {
        if !b.actors()[target].is_enemy() {
            return;
        }
        for i in 0..b.operator_count() {
            if let Some(state) = b.actor_mut(i).content_mut().get_mut::<State>() {
                state.shots.remove(&target);
            }
        }
    });
}
