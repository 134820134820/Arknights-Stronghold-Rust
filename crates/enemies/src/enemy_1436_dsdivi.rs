use super::*;

#[derive(Debug)]
struct Split;

#[derive(Debug)]
pub(super) struct Params {
    threshold: f64,
    bound: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        threshold: input.talent_or("0.hp_ratio", 0.5),
        bound: num(input.record, "offsetBound", 1.2),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    supports_child: true,
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..EnemyAttackProfile::default()
    }),
    taken: Some(|battle, source, ability, _, _| {
        let Some(&Params { threshold, bound }) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(source);
        if !actor.is_alive()
            || actor.flag(Flag::Silence)
            || actor.child_key().is_none()
            || actor.content().get::<Split>().is_some()
        {
            return;
        }
        let ratio = actor.effective_hp_ratio();
        if ratio < threshold {
            actor.content_mut().insert(Split);
            let (x, y) = actor.position();
            let px = x + (battle.rng_draw() * 2. - 1.) * bound;
            let py = y + (battle.rng_draw() * 2. - 1.) * bound;
            let (x, y) = if battle.ground_at(px, py) {
                (px, py)
            } else {
                (x, y)
            };
            battle.spawn_child_at(
                source,
                x,
                y,
                WaveChildSpawn {
                    hp_ratio: Some(ratio),
                    ..Default::default()
                },
            );
        }
    }),
    ..Hooks::EMPTY
};
