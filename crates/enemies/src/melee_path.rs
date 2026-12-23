// The attack counts as melee damage, but its shots still travel normally.
use super::*;

pub(super) fn read(_: AbilityInput<'_>) {}
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        melee_damage: true,
        ..Default::default()
    }),
    ..Hooks::EMPTY
};
