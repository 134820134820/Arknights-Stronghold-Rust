use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackType, Attr, Battle, Buff, CLIP_FRAME, DamageEvent, Flag, HealFilter, SkillActivation,
    SpGainOptions, SpSource, StatusEvent,
};
use std::collections::{HashMap, VecDeque};

const S1: &str = "skchr_tocka_1";
const S2: &str = "skchr_tocka_2";
const S3: &str = "skchr_tocka_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const BARRIER: &str = "tocka:s1:barrier:";
const SNOW_READY: &str = "tocka:snow";
const SHOT_MAX_AGE: f64 = 10.;

#[derive(Clone, Copy, Debug)]
struct Tocka {
    s1: Option<ShieldSkill>,
    s2: Option<HeartSkill>,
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

/// S2 意欲呼啸之心.
#[derive(Clone, Copy, Debug)]
struct HeartSkill {
    aspd: f64,
    duration: f64,
    targets: usize,
}

#[derive(Debug, Default)]
struct AutoCastAt(Option<f64>);

#[derive(Debug, Default)]
struct State {
    elapsed: Beat,
    /// Per target, the default attack's shots in flight: launch time, whether armed, the attack at launch.
    shots: HashMap<usize, VecDeque<(f64, bool, f64)>>,
    /// Serial of the waiting snow DoT instances.
    queued: u64,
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
    let s2 = (skill.id == S2).then(|| HeartSkill {
        aspd: n(bb, "attack_speed", 0.),
        duration: n(bb, "buff_duration", 0.),
        targets: n(bb, "max_target", 1.).floor().max(1.) as usize,
    });
    let config = Tocka {
        s1,
        s2,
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
        // the snow talent's DoT, required once the talent is there
        dot_scale: if snow.is_object() { need(snow, "attack@t2_magic_atk_scale", &unit.id)? } else { 0. },
    };
    if s2.is_some() {
        skill.kind = SkillKind::Duration;
        skill.duration = S2_CLIP;
        skill.rule = SkillTrigger::Never;
        skill.attack = Default::default();
        skill.attack.no_attack = true;
    } else if s1.is_some() {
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
    unit.kit_config = Some(std::sync::Arc::new(config));
    Ok(())
}

fn up(actor: &Actor) -> bool {
    actor.is_alive() && !actor.is_hidden()
}

fn effect_key(i: usize) -> String {
    format!("tocka:s3:{}", i + 1)
}

const S1_TRIGGER: &str = "tocka:s1";

fn s1_picks(b: &Battle, i: usize) -> Vec<usize> {
    let mut picks: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|&(j, a)| {
            a.is_operator()
                && up(a)
                && (j == i || !a.flag(Flag::Isolated))
                && b.range_tiles_of(i).any(|tile| tile == a.tile())
                && !a.buffs().iter().any(|buff| buff.status_key() == S1_TRIGGER)
        })
        .map(|(j, _)| j)
        .collect();
    // S1 picks the lowest HP ratio.
    b.sort_patients(HealFilter::HpRatioNewestFirst, &mut picks);
    picks
}

const S2_TRIGGER: &str = "tocka:s2:trigger";
const S2_AUTO: &str = "tocka:s2:auto_skill";
const S2_SHOT: &str = "tocka:s2:shot";
// The S2 cast lasts 2.1667 s and fires at 0.8 s. During all of it she neither attacks nor gains SP.
// The effect flies to the selected ally at S2_SPEED tiles per second from the moment the cast fires.
const S2_CLIP: f64 = 65. / 30.;
const S2_SPEED: f64 = 10.;

/// S2 picks: allies anywhere on the field (no tokens) with a non-passive skill and neither S2 effect
/// from any 冻河, the most recently deployed first; 冻河 herself only when no one else is.
fn s2_picks(b: &Battle, i: usize) -> Vec<usize> {
    let eligible = |j: usize, a: &Actor| {
        a.is_operator()
            && up(a)
            && a.unit_content().and_then(|c| c.skill.as_ref()).is_some_and(|k| k.kind != SkillKind::Passive)
            && !a.buffs().iter().any(|buff| buff.key == S2_TRIGGER || buff.key == S2_AUTO)
            && (j == i || !a.flag(Flag::Isolated))
    };
    let order = |b: &Battle, picks: &mut Vec<usize>| {
        picks.sort_by(|&j, &k| {
            let (a, d) = (&b.actors()[j], &b.actors()[k]);
            d.deployed_at().total_cmp(&a.deployed_at()).then(k.cmp(&j))
        })
    };
    let mut picks: Vec<_> = b.actors().iter().enumerate().filter(|&(j, a)| j != i && eligible(j, a)).map(|(j, _)| j).collect();
    if picks.is_empty() && eligible(i, &b.actors()[i]) {
        picks.push(i);
    }
    order(b, &mut picks);
    picks
}

/// S2 picks its allies when the cast fires, and a projectile flies to each.
fn s2_release(b: &mut Battle, i: usize) {
    let dt = b.dt();
    let Some(s2) = b.actors()[i].unit_config::<Tocka>().and_then(|c| c.s2) else { return };
    if !up(&b.actors()[i]) {
        return;
    }
    let (x, y) = b.actors()[i].position();
    let picks = s2_picks(b, i);
    if picks.is_empty() {
        // With no ally to pick, the cast fails and the SP is refunded.
        b.spell_found_no_target(i);
        return;
    }
    for holder in picks.into_iter().take(s2.targets) {
        let (hx, hy) = b.actors()[holder].position();
        let flight = (simcore_model::math::hypot(hx - x, hy - y) / S2_SPEED).max(CLIP_FRAME);
        let mut shot = Buff::new(&format!("{S2_SHOT}:{}", i + 1), Value::Null);
        shot.source = Some(i);
        shot.left = flight + dt;
        shot.ticker = Some(Cadence::delayed(flight).ticker(0., s2_land));
        b.actor_mut(holder).put(shot);
    }
}

/// The projectile lands: the trigger buff is applied, which arms 冻河's snow.
fn s2_land(b: &mut Battle, holder: usize, shot: &Buff) {
    b.actor_mut(holder).remove(&shot.key);
    let Some(i) = shot.source else { return };
    if !up(&b.actors()[holder]) || b.actors()[holder].buffs().iter().any(|buff| buff.key == S2_TRIGGER || buff.key == S2_AUTO) {
        return;
    }
    let mut held = Buff::new(S2_TRIGGER, Value::Null);
    held.source = Some(i);
    held.ticker = Some(Cadence::delayed(0.2).ticker(0., s2_trigger_tick));
    b.actor_mut(holder).put(held);
    if up(&b.actors()[i]) {
        b.actor_mut(i).put(Buff::new(SNOW_READY, Value::Null));
    }
}

/// Every 0.2 s: once the holder's skill can be cast, the holder gets the auto-cast buff,
/// 冻河's talent fires and the trigger ends.
fn s2_trigger_tick(b: &mut Battle, holder: usize, buff: &Buff) {
    if b.auto_skill_ready(holder) {
        s2_fire(b, holder, buff);
    }
}

/// The trigger's payoff, also given when the holder's own skill starts or is switched on.
fn s2_fire(b: &mut Battle, holder: usize, buff: &Buff) {
    let Some(i) = buff.source else { return };
    let Some(c) = b.actors()[i].unit_config::<Tocka>().copied() else { return };
    let Some(s2) = c.s2 else { return };
    b.actor_mut(holder).remove(S2_TRIGGER);
    let mut auto = Buff::new(S2_AUTO, json!({"aspd": s2.aspd}));
    auto.source = Some(i);
    auto.left = s2.duration;
    auto.ticker = Some(Cadence::delayed(0.2).ticker(0., s2_auto_tick));
    b.actor_mut(holder).put(auto);
    night(b, i, c);
}

/// The auto-cast buff, every 0.2 s: a manual skill casts itself as soon as it can.
fn s2_auto_tick(b: &mut Battle, holder: usize, _: &Buff) {
    let manual = b.actors()[holder].unit_content().and_then(|c| c.skill.as_ref()).is_some_and(|k| k.manual);
    if manual && b.actors()[holder].can_act() {
        b.activate_ready_skill(holder, SkillActivation::Explicit);
    }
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

/// Each 冻河 provides a separate shield. A new shield inherits at least the remaining value of the first.
fn barrier(b: &mut Battle, i: usize, holder: usize, s1: ShieldSkill, atk: f64) {
    let key = format!("{BARRIER}{}", i + 1);
    let old = b.actors()[holder]
        .buffs()
        .iter()
        .find(|buff| buff.key.starts_with(BARRIER))
        .map_or(0., Buff::absorption);
    let capacity = (atk * s1.scale).max(old);
    b.actor_mut(holder).remove(&key);
    if capacity > 0. {
        let mut buff = Buff::new(&key, Value::Null);
        buff.source = Some(i);
        buff.set_absorption(capacity);
        if s1.duration > 0. {
            buff.left = s1.duration;
            buff.ticker = Some(Cadence::delayed(1.).ticker(capacity / s1.duration, decay_barrier));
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
    barrier(b, i, holder, s1, buff.ticker.map_or(0., |ticker| ticker.data));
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

/// Prefer idle active skills, then any active skill. Break ties by SP bar, fullness and deployment recency.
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
            let rank = |a: &Actor| {
                let skill = a.unit_content().and_then(|c| c.skill.as_ref());
                let castable = skill.is_some_and(|k| k.kind != SkillKind::Passive);
                (castable && !a.active, castable, skill.is_some_and(|k| k.cost > 0.))
            };
            rank(a)
                .cmp(&rank(d))
                .then(a.skill_point_ratio().total_cmp(&d.skill_point_ratio()))
                .then(a.aggro_order().cmp(&d.aggro_order()))
                .then(j.cmp(&k))
        })
        .map(|(j, _)| j)
}

fn keep(_: &mut Battle, _: usize, _: &Buff) {}

fn place(b: &mut Battle, i: usize, holder: usize, s1: bool) {
    let key = if s1 {
        format!("tocka:s1:{}", i + 1)
    } else {
        effect_key(i)
    };
    let mut held = if s1 {
        Buff::new_status_as(&key, S1_TRIGGER, Value::Null)
    } else {
        Buff::new(&key, Value::Null)
    };
    if s1 {
        held.injury.observe = Some(observe_s1);
        let atk = b.actors()[i].attack();
        held.ticker = Some(Cadence::dormant().ticker(atk, keep));
    }
    held.source = Some(i);
    b.actor_mut(holder).put(held);
    if up(&b.actors()[i]) {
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
    buff.ticker = Some(Cadence::delayed(1.).ticker(c.decay, decay_atk));
    b.actor_mut(holder).put(buff);
}

fn night(b: &mut Battle, i: usize, c: Tocka) {
    if !up(&b.actors()[i]) {
        return;
    }
    b.gain_skill_points(i, c.talent_sp, SpSource::Talent, SpGainOptions::default());
    // Lowest HP ratio first; taunt does not affect the order.
    let target = b
        .injured_allies_in_range(i)
        .into_iter()
        .filter(|&j| b.actors()[j].is_operator() && (j == i || !b.actors()[j].flag(Flag::Isolated)))
        .min_by(|&j, &k| b.heal_order(HealFilter::HpRatio, j, k));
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
            place(b, i, j, false);
        }
    }
    night(b, i, c);
}

fn snow_damage(b: &mut Battle, target: usize, buff: &Buff) {
    let (Some(i), Some(ticker)) = (buff.source, buff.ticker) else {
        return;
    };
    let mut damage = DamageEvent::classified(
        Some(i), DamageType::Arts, ticker.data,
        DamagePath::NotApplicable,
        AttackType::Buff,
    );
    damage.tags = vec!["talent", "dot", "tocka:snow"];
    b.deal_damage(target, damage);
}

fn dot_key(i: usize) -> String {
    format!("tocka:snow:{}", i + 1)
}

/// Lays one instance of the second talent's periodic damage from `i` on `target`. Every application is its own
/// instance, but only the oldest one acts and keeps its 1 s clock. Later ones wait while their time runs
/// down, and the oldest of them takes over when it ends.
/// All instances from one source use the largest value among them.
fn lay_snow_dot(b: &mut Battle, i: usize, target: usize, value: f64, duration: f64) {
    let key = dot_key(i);
    let waiting = format!("{key}:q");
    let held = b.actors()[target]
        .buffs()
        .iter()
        .filter(|buff| buff.key == key || buff.key.starts_with(&waiting))
        .filter_map(|buff| buff.ticker)
        .fold(value, |max, ticker| max.max(ticker.data));
    let laid: Vec<Buff> = b.actors()[target]
        .buffs()
        .iter()
        .filter(|buff| buff.key == key || buff.key.starts_with(&waiting))
        .cloned()
        .collect();
    let running = !laid.is_empty();
    for mut buff in laid {
        if let Some(ticker) = buff.ticker.as_mut() {
            ticker.data = held;
        }
        b.actor_mut(target).put(buff);
    }
    let mut buff = Buff::new(&key, Value::Null);
    buff.source = Some(i);
    buff.left = duration;
    buff.ticker = Some(Cadence::delayed(1.).ticker(held, snow_damage));
    if running {
        let serial = {
            let state = b.actor_mut(i).content_mut().get_or_default::<State>();
            state.queued += 1;
            state.queued
        };
        buff.key = format!("{waiting}{serial:020}");
        buff.ticker = Some(Cadence::dormant().ticker(held, snow_damage));
    }
    b.actor_mut(target).put(buff);
}

/// The oldest waiting snow DoT takes over, with a fresh trigger clock, once the running one has ended.
fn promote_snow_dots(b: &mut Battle) {
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        if !a.is_enemy() || !a.is_alive() {
            continue;
        }
        let mut next: Vec<(String, String)> = Vec::new();
        for buff in a.buffs() {
            let Some(at) = buff.key.find(":q") else { continue };
            let head = &buff.key[..at];
            if !buff.key.starts_with("tocka:snow:") || a.buffs().iter().any(|other| other.key == head) {
                continue;
            }
            match next.iter_mut().find(|(h, _)| h == head) {
                Some(entry) if entry.1 <= buff.key => {}
                Some(entry) => entry.1 = buff.key.clone(),
                None => next.push((head.to_string(), buff.key.clone())),
            }
        }
        for (head, waiting) in next {
            let a = b.actor_mut(j);
            let Some(mut buff) = a.buffs().iter().find(|buff| buff.key == waiting).cloned() else { continue };
            a.remove(&waiting);
            buff.key = head;
            if let Some(ticker) = buff.ticker.as_mut() {
                ticker.restart(Cadence::delayed(1.));
            }
            a.put(buff);
        }
    }
}

fn snow_burst(
    b: &mut Battle,
    i: usize,
    main: usize,
    attack_id: simcore_engine::engine::AttackCast,
    atk: f64,
    c: Tocka,
) {
    let mut hit = Vec::new();
    if b.actors()[main].is_alive() {
        hit.push(main);
    }
    if c.snow_radius > 0. {
        let source = &b.actors()[i];
        let scale = source.mul(Attr::AtkScaleMul);
        let pos = b.actors()[main].position();
        for target in b
            .foes_overlapping_circle(pos, c.snow_radius)
            .into_iter()
            .filter(|&j| j != main)
        {
            if b.actors()[target].stealthed() {
                continue;
            }
            let amount = b.actors()[i].attack() * scale;
            let mut damage = attack_id.damage(
                DamageType::Phys, amount,
                DamagePath::Ranged,
                AttackType::Normal,
            );
            damage.off_target = true;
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
            lay_snow_dot(b, i, target, atk * c.dot_scale, c.snow_duration);
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(cast) = b.actor_mut(i).content_mut().get_mut::<AutoCastAt>() {
            cast.0 = None;
        }
    });
    on_kit_tick::<Tocka>(h, |b, now, slots| {
        promote_snow_dots(b);
        for &i in slots {
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Tocka>() else { continue };
            if (c.s1.is_some() || c.s2.is_some())
                && a.can_act()
                && b.auto_skill_ready(i)
                && !a
                    .content()
                    .get::<AutoCastAt>()
                    .and_then(|cast| cast.0)
                    .is_some_and(|at| now < at - 1e-9)
                && !(if c.s1.is_some() { s1_picks(b, i) } else { s2_picks(b, i) }).is_empty()
                && b.activate_ready_skill(i, SkillActivation::Explicit)
            {
                let a = b.actor_mut(i);
                let next = now + a.attack_period();
                a.content_mut().get_or_default::<AutoCastAt>().0 = Some(next);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        let Some(c) = b.actors()[i].unit_config::<Tocka>().copied() else {
            return;
        };
        // S1 picks its allies at the start of the cast and affects them when it fires.
        if let Some(s1) = c.s1 {
            let picks = s1_picks(b, i).into_iter().take(s1.targets).collect();
            b.set_spell_targets(i, picks);
            return;
        }
        if c.s2.is_some() {
            return;
        }
        if skill.id != S3 {
            return;
        }
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<State>()
            .elapsed.reset();
        if let Some(holder) = held_effect(b, i) {
            fire(b, i, holder, c);
        } else if let Some(holder) = by_ratio(b, i, None) {
            place(b, i, holder, false);
        }
    });
    h.on_skill_spell.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Tocka>().copied() else {
            return;
        };
        if c.s1.is_some() {
            for holder in b.spell_targets(i) {
                if up(&b.actors()[holder]) {
                    place(b, i, holder, true);
                }
            }
        } else if c.s2.is_some() {
            s2_release(b, i);
        }
    });
    h.install_unit.on(0, false, |b, i| {
        // Shared listeners register once, at the first Tocka's position in kit order.
        if b.actors()[i].unit_config::<Tocka>().is_some()
            && !b.actors()[..i]
                .iter()
                .any(|a| a.unit_config::<Tocka>().is_some())
        {
            b.hooks_mut().on_skill_start.on(1, false, |b, holder, skill| {
                if skill.cast_event_only {
                    return;
                }
                let trigger = b.actors()[holder].buffs().iter().find(|buff| buff.key == S2_TRIGGER).cloned();
                if let Some(buff) = trigger {
                    s2_fire(b, holder, &buff);
                }
                // A transfer may affect a future start only.
                let effects: Vec<_> = b.actors()[holder]
                    .buffs()
                    .iter()
                    .filter_map(|buff| {
                        let i = buff.source?;
                        // The medical bond's shelter comes from nobody on the field.
                        let c = b.actors().get(i)?.unit_config::<Tocka>().copied()?;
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
        let dt = b.dt();
        let Some(c) = b.actors()[i].unit_config::<Tocka>().copied() else {
            return;
        };
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        if state.elapsed.advance(dt, Cadence::delayed(1.)) {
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
    h.on_attack.on(0, false, |b, i, targets, is_skill, _| {
        if targets.is_empty() || is_skill || b.actors()[i].unit_config::<Tocka>().is_none() {
            return;
        }
        let now = b.time();
        let atk = b.actors()[i].attack();
        let a = b.actor_mut(i);
        let armed = a.buffs().iter().any(|buff| buff.key == SNOW_READY);
        if armed {
            a.remove(SNOW_READY);
        }
        let shots = &mut a.content_mut().get_or_default::<State>().shots;
        for &target in targets {
            // The shot keeps the ATK at launch.
            shots.entry(target).or_default().push_back((now, armed, atk));
        }
    });
    h.on_attack_buffs.on(0, false, |b, i, target, impact| {
        if let Some(c) = b.actors()[i].unit_config::<Tocka>().copied()
            && impact.is_skill()
            && c.stun > 0.
        {
            b.status(i, target, Status::Stun, c.stun);
        }
    });
    h.on_main_attack_hit.on(0, false, |b, i, target, impact| {
        let Some(c) = b.actors()[i].unit_config::<Tocka>().copied() else {
            return;
        };
        if impact.is_skill() {
            return;
        }
        let now = b.time();
        let shots = &mut b.actor_mut(i).content_mut().get_or_default::<State>().shots;
        let Some(queue) = shots.get_mut(&target) else {
            return;
        };
        while queue
            .front()
            .is_some_and(|(sent, _, _)| *sent < now - SHOT_MAX_AGE)
        {
            queue.pop_front();
        }
        let (armed, atk) = queue.pop_front().map_or((false, 0.), |(_, armed, atk)| (armed, atk));
        if queue.is_empty() {
            shots.remove(&target);
        }
        if armed {
            snow_burst(b, i, target, impact.attack(), atk, c);
        }
    });
    h.on_death_context.on(0, false, |b, target, _, _, _| {
        if !b.actors()[target].is_enemy() {
            return;
        }
        for i in b.ally_indices().collect::<Vec<_>>() {
            if let Some(state) = b.actor_mut(i).content_mut().get_mut::<State>() {
                state.shots.remove(&target);
            }
        }
    });
}
