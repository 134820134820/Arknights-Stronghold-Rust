use super::*;
use simcore_model::combat::Status;

#[derive(Clone, Debug)]
pub(super) struct Params {
    stealth: stealth::Params,
    stun: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        stun: input.talent_or("Combat.attack@stun", 0.),
        stealth: stealth::read(input),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        if let Some(params) = ability.config::<Params>() {
            stealth::apply(battle.actor_mut(i), params.stealth);
        }
    }),
    hit_out: Some(|battle, source, target, ability, hit| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        let duration = params.stun;
        if hit.is_attack() && hit.path != DamagePath::NotApplicable && duration > 0. {
            battle.status(source, target, Status::Stun, duration);
        }
    }),
    ..Hooks::EMPTY
};
