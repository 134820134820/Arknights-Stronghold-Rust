//! The enemy blink state: the enemy disappears for BLINK_BEGIN_TIME, is moved, then appears for BLINK_END_TIME.
//! Entering it releases the block. Throughout, the enemy cannot be blocked, is invincible and immune to
//! displacement, and neither moves nor attacks; a stun takes hold only once the state ends.
use super::*;

const BLINK_BEGIN_TIME: f64 = 0.25;
const BLINK_END_TIME: f64 = 0.25;
const BLINK: &str = "ab:blink";

pub(super) fn blink(battle: &mut Battle, i: usize, land: impl FnOnce(&mut Battle) + 'static) {
    let mut state = Buff::new(BLINK, Value::Null);
    state.left = BLINK_BEGIN_TIME + BLINK_END_TIME;
    state.flags = json!({"unblockable": true, "invulnerable": true, "noDisplace": true, "noMove": true, "disarm": true});
    battle.actor_mut(i).put(state);
    battle.after_effect(BLINK_BEGIN_TIME, false, move |b| {
        if b.actors()[i].is_alive() {
            land(b);
        }
    });
}
