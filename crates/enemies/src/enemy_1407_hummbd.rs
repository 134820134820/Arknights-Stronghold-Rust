use super::helpers::expose;
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Exposure {
    radius: f64,
    duration: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Exposure {
    Exposure {
        radius: input.talent_or("Expose.range_radius", 1.),
        duration: input.talent_or("Expose.weak[limit]", 0.),
        scale: input.talent_or("Expose.damage_scale", 1.),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    death: Some(|battle, source, ability, _| {
        let p = ability.config::<Exposure>().unwrap();
        if battle.actors()[source].flag(Flag::Silence) || p.duration <= 0. {
            return;
        }
        let (x, y) = battle.actors()[source].position();
        for j in 0..battle.actors().len() {
            let a = &battle.actors()[j];
            if a.is_enemy()
                || a.is_device()
                || !a.is_alive()
                || a.is_hidden()
                || !a.centre_in_circle(x, y, p.radius)
            {
                continue;
            }
            expose(battle, source, j, p.duration, p.scale);
        }
    }),
    ..Hooks::EMPTY
};
