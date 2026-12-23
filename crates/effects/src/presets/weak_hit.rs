use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context {
        definitions,
        ..
    } = *ctx;
    for (i, definition) in definitions.iter().enumerate() {
        if !definition.is_null() {
            effects.hit_modifiers_mut(i).weak_enemy_hit = true;
        }
    }
    true
}
