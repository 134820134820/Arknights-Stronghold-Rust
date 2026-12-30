// The scythe's healing ban while a skill is active. Its stats and its drain are separate effects.
use super::*;
use simcore_engine::engine::Buff;

#[derive(Debug, Clone, Copy)]
struct Scythe(usize);

pub(super) const HEAL_FREE: &str = "item:scythe:heal_free";

pub(super) fn apply(unit: usize, _: &str, _: &str, _: &Value, effects: &mut PlayerEffects) {
    effects.add_seat_hook(Scythe(unit));
}

pub(super) fn install(hooks: &mut Hooks) {
    // The ban starts with the skill's cast. A replacement skill can spend SP and announce its use
    // without ever casting.
    hooks.on_skill_open.on(0, false, |b, unit, skill| {
        if !crate::starts_skill(skill) {
            return;
        }
        let Some((effects, local)) = b.owner_effects(unit) else {
            return;
        };
        if effects
            .seat_hooks::<Scythe>()
            .iter()
            .any(|item| item.0 == local)
        {
            let mut buff = Buff::new(HEAL_FREE, Value::Null);
            buff.flags = json!({"healFree": true});
            b.actor_mut(unit).put(buff);
        }
    });
    hooks.on_skill_end.on(0, false, |b, unit, _| {
        b.actor_mut(unit).remove(HEAL_FREE);
    });
}
