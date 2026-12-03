use super::*;

pub(super) fn apply(i: usize, p: Option<&Value>, effects: &mut PlayerEffects) {
    let Some(p) = p.filter(|p| n(&p["duration"]) > 0.0) else {
        return;
    };
    effects.add_seat_hook(ConcealOnDamage::new(i, n(&p["duration"])));
}
