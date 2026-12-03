use super::*;
pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    gain_buff::RespawnCut::read(ctx.p, ctx.player, effects).is_some()
}
