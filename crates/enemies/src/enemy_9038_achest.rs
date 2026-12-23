// This enemy never attacks.
use super::*;

pub(super) fn read(_: AbilityInput<'_>) {}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let mut buff = Buff::new("reg:hostage", Value::Null);
        buff.persist = true;
        buff.flags = json!({"noMove": true});
        battle.actor_mut(i).put(buff);
    }),
    ..Hooks::EMPTY
};
