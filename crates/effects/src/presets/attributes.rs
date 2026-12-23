use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context {
        id,
        p,
        ..
    } = *ctx;
    let mut mods = modifiers(n(&p["atk"]), 0.0, n(&p["max_hp"]));
    put(&mut mods, "aspd", n(&p["attack_speed"]));
    let (tag, mods, elite_only) = (
        format!("band:{id}:attributes"),
        mods,
        enabled(&p["filter_autochess_golden"]),
    );
    ctx.buff(effects, tag, mods, elite_only);
    true
}
