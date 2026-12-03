use super::chess_item_4_04_e_a::{Condition, ItemHit, Stage};
use super::*;

pub(super) fn apply(unit: usize, _: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let scale = number(&p["damage_scale"]).unwrap_or(1.);
    if scale != 1. {
        effects.add_seat_hook(ItemHit {
            unit,
            scale,
            condition: Condition::Burst,
            // act3autochess_equip_acarm158_global_buff: DamageScale.
            stage: Stage::DamageScale,
        });
    }
}
