use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let p = ctx.p;
    let left = number(&p["max_respawn_cnt"]).unwrap_or(3.0).floor() as i64;
    if left > 0 {
        effects.add_hook(ReviveOnExit::guaranteed(12, None, left));
    }
    true
}
