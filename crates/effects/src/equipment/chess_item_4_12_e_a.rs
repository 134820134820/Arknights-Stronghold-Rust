use super::chess_item_4_04_e_a::{Condition, ItemHit, Stage};
use super::*;

pub(super) fn apply(unit: usize, _: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let scale = number(&p["damage_scale"]).unwrap_or(1.0);
    if scale != 1.0 {
        effects.add_seat_hook(ItemHit {
            unit,
            scale,
            condition: Condition::ResistibleEffect,
            // This bonus applies after mitigation.
            stage: Stage::DamageScale,
        });
    }
}
