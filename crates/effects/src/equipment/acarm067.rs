use super::*;

pub(super) fn apply(i: usize, _: Option<&Value>, effects: &mut PlayerEffects) {
    effects.add_hook(WeakEquipment(i));
}
