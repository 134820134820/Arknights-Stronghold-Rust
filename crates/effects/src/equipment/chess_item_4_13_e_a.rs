use super::chess_item_4_04_e_a::{Condition, ItemHit, Stage};
use super::*;

pub(super) fn apply(unit: usize, _: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let scale = number(&p["atk_scale"]).unwrap_or(1.0);
    let probability = n(&p["prob"]);
    if scale != 1.0 && probability > 0.0 {
        effects.add_seat_hook(ItemHit {
            unit,
            scale,
            condition: Condition::Chance(probability),
            // A successful roll raises this attack to 130% before mitigation.
            stage: Stage::AttackScale,
        });
    }
}
