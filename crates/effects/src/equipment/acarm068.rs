use super::*;
use std::{cell::Cell, collections::BTreeMap, rc::Rc};

// The wearer has one revive count, checked against each copy's own cap.
// Keep it across deployments and temporary equipment loans.
#[derive(Debug, Default)]
struct CocoonUses(BTreeMap<usize, Rc<Cell<i64>>>);

pub(super) fn apply(i: usize, p: Option<&Value>, effects: &mut PlayerEffects) {
    let Some(p) = p else { return };
    let left = number(&p["max_respawn_cnt"]).unwrap_or(1.0).floor() as i64;
    if left > 0 {
        let used = effects
            .seat_state
            .get_or_default::<CocoonUses>()
            .0
            .entry(i)
            .or_default()
            .clone();
        effects.add_hook(ReviveOnExit::shared(13, i, left, used));
    }
}
