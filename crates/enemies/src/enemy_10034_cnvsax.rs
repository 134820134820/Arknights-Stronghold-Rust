use super::*;
use simcore_model::math::hypot;
use simcore_engine::engine::DamageEvent;

const CHANNEL: &str = "ab:channel";

#[derive(Clone, Debug)]
pub(super) struct Params {
    skill: Value,
    range: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skill: input.skill("fire").clone(),
        range: num(input.record, "range", 2.5),
    }
}

#[derive(Debug)]
struct NoAttack(bool);

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let actor = battle.actor_mut(i);
        let mut buff = Buff::new(stealth::STEALTH_BUFF, Value::Null);
        buff.flags = json!({"stealth": true});
        buff.stealth_restore = 0.;
        buff.persist = true;
        actor.put(buff);
        actor.content_mut().insert(NoAttack(true));
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let skill = &ability.config::<Params>().unwrap().skill;
        let actor = battle.actor_mut(i);
        // The normal attack profile retains this tick-end value through the next attack phase.
        let stealthed = actor.stealthed();
        actor.content_mut().insert(NoAttack(stealthed));
        // Two modes: invisible, without an attack (`suppress` below), and seen, whose attack and `fire` are ready as
        // it enters it.
        let mode = usize::from(!stealthed);
        if actor.enemy_mode() != mode {
            actor.switch_enemy_mode(mode);
            actor.content_mut().insert(AbilityReady(f64::NEG_INFINITY));
        }
        // The jazzman attacks only while visible; being blocked reveals it. Once it has first been seen, the timer
        // of `fire` runs only while it is visible.
        tick_mode_skill(actor, "fire", num(skill, "initCooldown", 0.), !stealthed, false);
    }),
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        melee: true,
        suppress: actor
            .content()
            .get::<NoAttack>()
            .is_none_or(|state| state.0),
        ..Default::default()
    }),
    attack_turn: Some(cast),
    ..Hooks::EMPTY
};

/// Flight speed of the lasso, in tiles per second.
const LASSO_SPEED: f64 = 10.;

/// When the ability's own cooldown, set as the lasso ends, is over. A cast needs both this and the skill's timer.
#[derive(Debug, Default)]
struct AbilityReady(f64);

fn cast(battle: &mut Battle, source: usize, ability: &EnemyAbility, _: bool) -> Option<f64> {
    let dt = battle.dt();
    let p = ability.config::<Params>().unwrap();
    let now = battle.time();
    let actor = &battle.actors()[source];
    if p.skill.is_null()
        || actor.stealthed()
        || !can_cast_skill(actor, now, "fire")
        || actor.buffs().iter().any(|buff| buff.key == CHANNEL)
        || actor.content().get::<AbilityReady>().is_some_and(|ready| now + 1e-9 < ready.0)
        || skill_timer(actor, "fire").unwrap_or(num(&p.skill, "initCooldown", 0.))
            > 1e-9
    {
        return None;
    }
    // A target in range is needed to start, but the lasso picks its own target when it is thrown.
    battle.enemy_skill_targets(source, p.range).into_iter().next()?;
    let range = p.range;
    let bb = &p.skill["bb"];
    let duration = num(bb, "enemy_cnvsax[cd].duration", 0.);
    let interval = num(bb, "hit_interval", 0.5);
    if duration <= 0. || interval <= 0. {
        return None;
    }
    let scale = num(bb, "atk_scale", 0.);
    let burn = num(bb, "ep_damage_ratio", 0.);
    let cooldown = num(&p.skill, "cooldown", 0.);
    let actor = battle.actor_mut(source);
    // The lasso is thrown one attack interval after the cast starts. The cast lasts as long as the lasso does, so
    // it is ended explicitly.
    let throw = now + actor.interval();
    begin_skill(actor, "fire", cooldown, f64::INFINITY);
    let serial = cast_serial(actor, "fire");
    let mut buff = Buff::new(CHANNEL, Value::Null);
    // Channelling stops its walk without counting as an immobilizing effect.
    buff.hold_route_movement = true;
    buff.flags = json!({"disarm": true});
    buff.persist = true;
    actor.put(buff);
    // The cooldown lasts `duration` from the throw and interrupts the cast as it ends.
    let (mut connect, mut cd_end, mut pulses) = (f64::INFINITY, f64::INFINITY, 0.);
    let mut target = usize::MAX;
    let mut missed = false;
    battle.every_effect(dt, false, move |b| {
        let now = b.time();
        let e = &b.actors()[source];
        let stopped = !cast_live(e, "fire", serial);
        // Silence and stun break the lasso, and the ability's cooldown then runs from that moment.
        let broken = e.flag(Flag::Silence) || e.flag(Flag::Stun);
        if !stopped && !broken && cd_end.is_infinite() && now + 1e-9 >= throw {
            match b.enemy_skill_targets(source, range).into_iter().next() {
                Some(j) => {
                    target = j;
                    let from = b.actors()[source].position();
                    let to = b.actors()[target].position();
                    connect = now + hypot(to.0 - from.0, to.1 - from.1) / LASSO_SPEED;
                    cd_end = now + duration;
                }
                // nobody to throw at: the ability ends before its spell, its cooldown untouched
                None => missed = true,
            }
        }
        let done = stopped
            || missed
            || broken
            || (cd_end.is_finite() && !b.actors()[target].is_alive())
            || now + 1e-9 >= cd_end;
        if done {
            let ready = if cd_end.is_infinite() {
                f64::NEG_INFINITY
            } else if broken {
                now + cooldown
            } else {
                cd_end + cooldown
            };
            let e = b.actor_mut(source);
            e.remove(CHANNEL);
            e.content_mut().insert(AbilityReady(ready));
            if !stopped {
                finish_skill_cast(e, "fire");
            }
            return false;
        }
        // The lasso strikes as it connects and every `hit_interval` after that.
        if now + 1e-9 >= connect + pulses * interval {
            pulses += 1.;
            let atk = b.actors()[source].attack();
            helpers::hurt(b, Some(source), target, atk * scale, DamageType::Arts);
            if burn > 0. && b.actors()[target].is_alive() {
                let mut event = DamageEvent::new(
                    Some(source),
                    DamageType::Element,
                    b.actors()[source].attack() * burn,
                );
                event.element = Some("burn");
                event.tags.push("enemyAbility");
                b.deal_damage(target, event);
            }
        }
        true
    });
    Some(0.)
}
