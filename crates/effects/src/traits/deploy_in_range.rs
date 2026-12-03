use super::*;
#[derive(Debug)]
struct DeployGrant {
    unit: usize,
    grant: usize,
}
pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    if !LayerGrant::supports(ctx, false)
        || n(&ctx.p["at_root"]) != 1.
        || !s(&ctx.p["range_id"]).is_empty()
    {
        return false;
    }
    let grant = LayerGrant::from_context(ctx, effects);
    effects.add_seat_hook(DeployGrant { unit: ctx.i, grant });
    true
}
pub(super) fn fire(battle: &mut simcore_engine::engine::Battle, target: usize) {
    if !battle.actors()[target].is_operator() {
        return;
    }
    let (effects, roster) = battle.player_effect_roster(battle.field_slot(target));
    let grants: Vec<_> = effects
        .seat_hooks::<DeployGrant>()
        .iter()
        .map(|grant| (roster.start + grant.unit, grant.grant))
        .collect();
    for (unit, grant) in grants {
        if battle.in_current_or_base_range(unit, target) {
            LayerGrant::give(battle, grant, unit, None);
        }
    }
}
