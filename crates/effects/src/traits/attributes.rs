use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let p = ctx.p;
    let mut mods = modifiers(n(&p["atk"]), 0.0, n(&p["max_hp"]));
    for (field, attr) in [
        ("sp_recovery_per_sec", "spRecoveryFlat"),
        ("attack_speed", "aspd"),
    ] {
        if n(&p[field]) != 0.0 {
            put(&mut mods, attr, n(&p[field]));
        }
    }
    ctx.buff(effects, mods);
    true
}
