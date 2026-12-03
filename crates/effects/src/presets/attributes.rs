use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context {
        command,
        data,
        id,
        p,
        ..
    } = *ctx;
    if command.is_empty() && s(&data["family"]) != "regulation" {
        return true;
    }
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
