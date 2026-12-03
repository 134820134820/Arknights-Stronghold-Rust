use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context {
        data, mode, id, p, ..
    } = *ctx;
    if !list(&data["standard_modes"]).contains(mode) {
        return true;
    }
    let (tag, mods, elite_only) = (
        format!("band:{id}:standard"),
        modifiers(n(&p["atk"]), n(&p["def"]), n(&p["max_hp"])),
        false,
    );
    ctx.buff(effects, tag, mods, elite_only);
    true
}
