use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let Context {
        id,
        p,
        definitions,
        elite,
        ..
    } = *ctx;
    let taken = (1.0 - n(&p["damage_resistance"])).max(0.0);
    let mods = Map::from_iter([
        ("physTakenMul".into(), json!(taken)),
        ("artsTakenMul".into(), json!(taken)),
    ]);
    let key = format!("bond:{id}");
    for (i, unit) in definitions
        .iter()
        .enumerate()
        .filter(|(_, unit)| !unit.is_null())
    {
        push(&mut effects.buffs[i], key.clone(), mods.clone());
        if ctx.member(unit) {
            let default = if elite[i] {
                &p["damage_scale_extra"]
            } else {
                &p["damage_scale_normal"]
            };
            push(
                &mut effects.buffs[i],
                format!("{key}:dmg"),
                Map::from_iter([("dmgDealtMul".into(), json!(default.as_f64().unwrap_or(1.0)))]),
            );
        }
    }
    Ok(())
}
