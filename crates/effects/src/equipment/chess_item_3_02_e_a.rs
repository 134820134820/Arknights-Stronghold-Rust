use super::chess_item_4_04_e_a::{Condition, ItemHit, Stage};
use super::*;

pub(super) fn apply(unit: usize, p: Option<&Value>, effects: &mut PlayerEffects) {
    if let Some(p) = p {
        effects.add_seat_hook(ItemHit {
            unit,
            scale: number(&p["damage_scale"]).unwrap_or(1.0),
            condition: Condition::Distant(number(&p["radius"]).unwrap_or(3.0)),
            // This item scales damage after mitigation.
            stage: Stage::DamageScale,
        });
    }
}
