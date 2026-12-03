use super::*;
pub(super) fn read(_: AbilityInput<'_>) {}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let e = battle.actor_mut(i);
        let mut f = Buff::new("boss:equip", Value::Null);
        f.persist = true;
        f.flags = json!({"invulnerable":true,"untargetable":true,"noMove":true});
        e.put(f);
    }),
    ..Hooks::EMPTY
};
