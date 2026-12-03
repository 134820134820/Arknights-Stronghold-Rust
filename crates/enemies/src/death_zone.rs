use super::*;
use pollution::Zone;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    radius: f64,
    life: f64,
    low: f64,
    high: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        radius: input.talent_or("PollutedDie.projectile_range", 1.),
        life: input.talent_or("PollutedDie.projectile_life_time", 0.),
        low: input.talent_or("PollutedDie.polluted_damage_low", 0.),
        high: input.talent_or("PollutedDie.polluted_damage_high", 0.),
    }
}

pub(super) fn death(battle: &mut Battle, parent: usize, ability: &EnemyAbility, _: Option<usize>) {
    let Some(&Params {
        radius,
        life,
        low,
        high,
    }) = ability.config::<Params>()
    else {
        return;
    };
    let actor = &battle.actors()[parent];
    let (x, y) = actor.position();
    if !actor.flag(Flag::Silence) {
        battle.schedule_wave(
            1.,
            Zone {
                source: parent,
                x,
                y,
                radius,
                left: life,
                low,
                high,
            },
            false,
        );
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    death: Some(death),
    ..Hooks::EMPTY
};
