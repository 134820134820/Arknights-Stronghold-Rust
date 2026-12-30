use super::helpers::{area_allies, hurt};
use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("Boom.atk_scale", 3.5)
}

pub(super) const HOOKS: Hooks = Hooks {
    death: Some(|battle, source, ability, _| {
        let actor = &battle.actors()[source];
        if actor.flag(Flag::Silence) {
            return;
        }
        let (x, y) = actor.position();
        let amount = actor.attack() * ability.config::<f64>().unwrap();
        battle.after_effect(1., false, move |battle| {
            let targets: Vec<_> = area_allies(battle, source, x, y, 1.3).collect();
            for i in targets {
                hurt(battle, None, i, amount, DamageType::Phys, DamagePath::NotApplicable, AttackType::Splash);
            }
        });
    }),
    ..Hooks::EMPTY
};
