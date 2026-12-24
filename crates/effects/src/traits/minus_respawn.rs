use super::*;
pub(super) fn apply(ctx: &Context<'_>, _: &mut PlayerEffects) -> bool {
    gain_buff::RespawnCut::read(ctx.p).is_some()
}
