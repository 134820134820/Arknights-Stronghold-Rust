use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context {
        data,
        definitions,
        positions,
        ..
    } = *ctx;
    let ranged_only = !data["family"].is_null() && s(&data["family"]) != "regulation";
    for (i, definition) in definitions.iter().enumerate() {
        if !definition.is_null() && (!ranged_only || positions[i] == "RANGED") {
            effects.hit_modifiers_mut(i).weak_enemy_hit = true;
        }
    }
    true
}
