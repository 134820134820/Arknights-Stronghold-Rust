use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let Context {
        id, p, definitions, ..
    } = *ctx;
    let members: Vec<_> = definitions.iter().map(|unit| ctx.member(unit)).collect();
    effects.seat_state.insert(SkillEndSp::new(
        id,
        members,
        n(&p["base_prob"]),
        n(&p["prob_per_stack"]),
        number(&p["power_bond_stack_cnt"]),
        n(&p["normal_sp"]),
        n(&p["power_sp"]),
    ));
    Ok(())
}
