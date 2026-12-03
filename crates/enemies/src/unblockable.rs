use super::helpers::unblockable;
use super::*;

pub(super) fn read(_: AbilityInput<'_>) {}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, source, _| unblockable(battle.actor_mut(source))),
    ..Hooks::EMPTY
};
