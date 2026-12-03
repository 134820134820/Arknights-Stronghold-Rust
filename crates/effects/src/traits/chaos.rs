use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let i = ctx.i;
    effects.hit_modifiers_mut(i).weak_enemy_calculation = true;
    true
}
