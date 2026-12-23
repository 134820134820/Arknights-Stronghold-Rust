//! The enemy blink state: the enemy disappears for BLINK_BEGIN_TIME, is moved, then appears for BLINK_END_TIME.
//! Entering it releases the block. Throughout, the enemy cannot be blocked, is invincible and immune to
//! displacement, and neither moves nor attacks; a stun takes hold only once the state ends.
use super::*;

const BLINK_BEGIN_TIME: f64 = 0.25;
const BLINK_END_TIME: f64 = 0.25;
const BLINK: &str = "ab:blink";

/// Enter the BLINK state now and land at `to` after BLINK_BEGIN_TIME, taking the route on from there.
pub(super) fn blink(battle: &mut Battle, i: usize, to: (f64, f64)) {
    let mut state = Buff::new(BLINK, Value::Null);
    state.left = BLINK_BEGIN_TIME + BLINK_END_TIME;
    state.flags = json!({"unblockable": true, "invulnerable": true, "noDisplace": true, "noMove": true, "disarm": true});
    battle.actor_mut(i).put(state);
    battle.after_effect(BLINK_BEGIN_TIME, false, move |b| {
        let actor = b.actor_mut(i);
        if actor.is_alive() {
            actor.set_position(to);
            actor.clear_route();
        }
    });
}
