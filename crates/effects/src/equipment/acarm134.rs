use super::*;

pub(super) fn apply(i: usize, _: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let sp = n(&p["sp"]);
    if sp > 0.0 {
        effects.add_seat_hook(DeathInRangeSp(i, sp));
    }
}
