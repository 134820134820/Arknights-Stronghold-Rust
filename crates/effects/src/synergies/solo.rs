use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let p = ctx.p;
    let key = format!("bond:{}", ctx.id);
    let mods = modifiers(n(&p["atk"]), 0.0, n(&p["max_hp"]));
    for (i, unit) in ctx.definitions.iter().enumerate() {
        if ctx.member(unit) {
            effects.grant_deployment_sp(i, n(&p["sp"]));
            push(&mut effects.buffs[i], key.clone(), mods.clone());
        }
    }
    Ok(())
}
