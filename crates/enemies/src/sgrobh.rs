use super::*;
pub(super) fn read(_: AbilityInput<'_>) {}
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        max_targets: Some(2),
        ..Default::default()
    }),
    ..Hooks::EMPTY
};
