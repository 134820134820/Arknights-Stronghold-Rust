use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let Context {
        mark, buff, tag, ..
    } = *ctx;
    if let Some(unit) = ctx.unit() {
        let id = mark["id"]
            .as_i64()
            .ok_or_else(|| unsupported("command mark ID", tag))?;
        let chance =
            number(&buff["p"]["prob"]).ok_or_else(|| unsupported("command probability", tag))?;
        effects.add_seat_hook(AttackShield::new(
            unit,
            format!("command:shield:{id}"),
            chance,
        ));
    }
    Ok(())
}
