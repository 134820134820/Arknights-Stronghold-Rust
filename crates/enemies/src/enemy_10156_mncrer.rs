use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    radius: f64,
    heal_scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        radius: input.talent_or("Boom.projectile_range", 1.),
        heal_scale: input.talent_or("Boom.heal_scale", 0.),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    death: Some(death),
    ..Hooks::EMPTY
};

const HEAL_DELAY: f64 = 0.7;

fn death(battle: &mut Battle, source: usize, ability: &EnemyAbility, _: Option<usize>) {
    let origin = &battle.actors()[source];
    if origin.flag(Flag::Silence) {
        return;
    }
    let params = ability.config::<Params>().unwrap();
    let (x, y) = origin.position();
    let amount = origin.attack() * params.heal_scale;
    let radius = params.radius;
    battle.after_effect(HEAL_DELAY, false, move |battle| {
        let targets: Vec<_> = battle
            .actors()
            .iter()
            .enumerate()
            .filter(|(i, actor)| {
                *i != source
                    && actor.is_enemy()
                    && actor.is_alive()
                    && !actor.is_hidden()
                    && actor.overlaps_circle(x, y, radius)
            })
            .map(|(i, _)| i)
            .collect();
        for target in targets {
            battle.heal(source, target, amount, false);
        }
    });
}
