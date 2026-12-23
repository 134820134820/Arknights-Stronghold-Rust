//! A skill picked in place of the enemy's main attack.
//!
//! Such a skill is picked on the frame the main attack (or, when blocked, the melee attack) is ready,
//! and the cast restarts that attack's interval. The engine asks a kit's `attack_turn` on that frame;
//! the kit's tick only runs the skill's timer. Timers run after the pick, so the pick
//! reads the previous frame's timer.
use simcore_engine::engine::Actor;

/// Enemies that have no real attack while unblocked: that attack slot is always ready and never fires,
/// so their skills wait only for their own timers.
const EMPTY_ACTIVE_ATTACK: &[&str] = &[
    "enemy_1321_wdarft",  // No melee attack when blocked either.
    "enemy_1430_lrrook",  // No melee attack when blocked either.
    "enemy_1539_reid",    // Melee when blocked; does not look for targets while rushing.
    "enemy_10001_trslim", // Melee when blocked; does not look for targets while running.
    "enemy_10077_mpbarr", // Melee when blocked.
];

/// Whether `enemy` has no real attack while unblocked (EMPTY_ACTIVE_ATTACK).
pub(super) fn empty_attack(enemy: &str) -> bool {
    EMPTY_ACTIVE_ATTACK.contains(&enemy)
}

/// Whether skill `key`'s timer has run out (skill_slots::skill_timer_out).
pub(super) fn ready(a: &Actor, key: &str, initial: f64) -> bool {
    super::skill_timer_out(a, key, initial)
}
