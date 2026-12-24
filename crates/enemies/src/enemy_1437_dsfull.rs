use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    first: f64,
    second: f64,
    speed: f64,
    count: usize,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let first = input.talent_or("0.prob1", 0.2); // chance of the first child type
    Params {
        first,
        second: first + input.talent_or("0.prob2", 0.5), // cumulative with the second type's chance
        // a multiplier on move speed
        speed: input.talent_or("0.move_speed", 2.),
        count: input.talent_or("0.cnt", 1.).floor().clamp(0., 20.) as usize,
    }
}

#[derive(Debug)]
struct Brood(usize);

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    // The child type is drawn once on entry, so the order of deaths cannot change it.
    spawn: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let roll = battle.rng_draw();
        let slot = if roll < p.first {
            0
        } else if roll < p.second {
            1
        } else {
            2
        };
        battle.actor_mut(source).content_mut().insert(Brood(slot));
    }),
    // The chosen child appears on its parent's tile and follows its route.
    death: Some(|battle, source, ability, _| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let Some(&Brood(slot)) = battle.actors()[source].content().get::<Brood>() else {
            return;
        };
        let (x, y) = battle.passable_center(source);
        let options = WaveChildSpawn {
            slot,
            ..battle.walking_child()
        };
        for _ in 0..p.count {
            if let Some(index) = battle.spawn_child_at(source, x, y, options) {
                let mut speed = Buff::new("reg:fast", json!({"movePct": p.speed}));
                speed.persist = true;
                battle.actor_mut(index).put(speed);
            }
        }
    }),
    ..Hooks::EMPTY
};
