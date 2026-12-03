use super::*;
use simcore_engine::engine::StatusEvent;
use simcore_model::combat::Status;
pub(super) fn read(a: AbilityInput<'_>) -> f64 {
    a.talent_or("StunAfterUnbalance.stun", 0.)
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| {
        if displaced(b.actor_mut(i)).is_some() {
            b.apply_status(
                None,
                i,
                StatusEvent::new(Status::Stun, *a.config::<f64>().unwrap()),
            );
        }
    }),
    ..Hooks::EMPTY
};
