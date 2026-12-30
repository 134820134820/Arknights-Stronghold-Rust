use super::*;

pub(super) fn read(_: AbilityInput<'_>) {}

pub(super) const HOOKS: Hooks = Hooks {
    supports_child: true,
    after_attack: Some(|b, i, _, _, _| b.kill_wave_actor(i, None)),
    ..Hooks::EMPTY
};
