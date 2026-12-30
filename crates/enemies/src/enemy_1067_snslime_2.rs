use super::helpers::{area_allies, hurt};
use super::*;
use simcore_engine::engine::StatusEvent;
use simcore_model::combat::Status;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    scale: f64,
    cold: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        scale: input.talent_or("boom.atk_scale", 2.),
        cold: input.talent_or("boom.freeze", 10.),
    }
}

pub(super) fn explode(battle: &mut Battle, source: usize, p: Params) {
    let actor = &battle.actors()[source];
    if actor.flag(Flag::Silence) {
        return;
    }
    let (x, y) = actor.position();
    let Params { scale, cold } = p;
    let amount = actor.attack() * scale;
    battle.after_effect(1., false, move |battle| {
        // The burst comes after a 1 s delay.
        let targets: Vec<_> = area_allies(battle, source, x, y, 1.65) // burst radius
            .filter(|&target| !battle.actors()[target].is_flying())
            .collect();
        for target in targets {
            if scale > 0. {
                hurt(
                    battle, Some(source), target, amount, DamageType::Phys,
                    DamagePath::NotApplicable,
                    AttackType::Splash,
                );
            }
            if cold > 0. && battle.actors()[target].is_alive() {
                battle.apply_status(Some(source), target, StatusEvent::new(Status::Cold, cold));
            }
        }
    });
}

pub(super) const HOOKS: Hooks = Hooks {
    death: Some(|battle, source, ability, _| {
        if let Some(&params) = ability.config::<Params>() {
            explode(battle, source, params);
        }
    }),
    ..Hooks::EMPTY
};
