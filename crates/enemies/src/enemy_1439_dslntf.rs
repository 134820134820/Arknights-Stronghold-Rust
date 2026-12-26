use super::helpers::{area_allies, elem};
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    speed: f64,
    radius: f64,
    ratio: f64,
    interval: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        // a multiplier on move speed
        speed: input.talent_or("0.move_speed", 0.),
        radius: input.talent_or("1.range_radius", 0.),
        ratio: input.talent_or("1.ep_damage_ratio", 0.),
        interval: input.talent_or("1.interval", 1.),
    }
}

#[derive(Debug, Default)]
struct Nucleus {
    active: bool,
    elapsed: f64,
}

#[derive(Debug)]
struct ToxinAt(f64);

pub(super) const HOOKS: Hooks = Hooks {
    // A dormant nucleus cannot attack.
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        suppress: !actor.content().get::<Nucleus>().is_some_and(|n| n.active),
        ..Default::default()
    }),
    // The first damage it takes wakes it and ends its current wait on the route.
    taken: Some(|battle, source, ability, _, _| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(source);
        if std::mem::replace(
            &mut actor.content_mut().get_or_default::<Nucleus>().active,
            true,
        ) {
            return;
        }
        let mut buff = Buff::new("ab:combat", json!({"movePct": p.speed}));
        buff.persist = true;
        actor.put(buff);
        actor.switch_enemy_mode(1); // the ability's own mode
        actor.skip_route_wait();
    }),
    tick_hidden: true,
    // Each target takes at most one aura pulse per interval, however many nuclei are in range.
    tick: Some(|battle, source, ability| {
        let dt = battle.dt();
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(source);
        let state = actor.content_mut().get_or_default::<Nucleus>();
        if p.interval > 0. {
            state.elapsed += dt;
            if state.elapsed < p.interval - 1e-9 {
                return;
            }
            // Catch up on at most four intervals per tick.
            for _ in 0..4 {
                if state.elapsed < p.interval - 1e-9 {
                    break;
                }
                state.elapsed -= p.interval;
            }
        }
        if !state.active {
            return;
        }
        let (x, y) = actor.position();
        let now = battle.time();
        let targets: Vec<_> = area_allies(battle, source, x, y, p.radius).collect();
        for target in targets {
            let actor = battle.actor_mut(target);
            if actor
                .content()
                .get::<ToxinAt>()
                .is_some_and(|old| now - old.0 < p.interval - 1e-6)
            {
                continue;
            }
            actor.content_mut().insert(ToxinAt(now));
            let amount = battle.actors()[source].attack() * p.ratio;
            elem(battle, source, target, amount, "neural");
        }
    }),
    ..Hooks::EMPTY
};
