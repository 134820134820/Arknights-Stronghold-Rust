//! Casts whose effects last as long as the cast does: beams, shields held through a channel, a buff the
//! cast holds. They follow the cast of the skill the kit began.
use super::*;

/// Whether cast `serial` of skill `key` (cast_serial as it began) is still going: not yet run out, not interrupted,
/// and no later cast of it begun. tick_skill ends a cast on the tick it runs out or is interrupted.
pub(super) fn casting(a: &Actor, key: &str, serial: u64) -> bool {
    cast_running(a, key, serial)
}

/// Interrupt the cast in progress from outside the enemy's own logic, e.g. from a buff. As for any other
/// interrupt, the skill's full cooldown restarts, and the main attack's too where the skill resets it.
pub(super) fn interrupt_skill_cast(a: &mut Actor, key: &'static str) {
    detach_skill(a, key);
}
