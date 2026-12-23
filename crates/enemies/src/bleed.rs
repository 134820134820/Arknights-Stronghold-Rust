// Bleed, applied by both versions of 逐腐兽.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Bleed {
    damage: f64,
    duration: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Bleed {
    Bleed {
        damage: input.talent_or("Bleeding.attack@bleeding_damage", 0.),
        duration: input.talent_or("Bleeding.attack@duration", 0.),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    dealt: Some(|b, _, target, a, _, _| {
        let p = a.config::<Bleed>().unwrap();
        if p.damage > 0. && p.duration > 0. {
            b.actor_mut(target).apply_enemy_bleed(p.damage, p.duration);
        }
    }),
    ..Hooks::EMPTY
};
