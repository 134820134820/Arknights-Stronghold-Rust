use super::*;

pub(super) fn apply(i: usize, p: Option<&Value>, effects: &mut PlayerEffects) {
    let Some(p) = p else { return };
    let left = number(&p["max_respawn_cnt"]).unwrap_or(1.0).floor() as i64;
    if left > 0 {
        effects.add_hook(ReviveOnExit::guaranteed(13, Some(i), left));
    };
}
