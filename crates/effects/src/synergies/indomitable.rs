use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let Context {
        p, tier, positions, ..
    } = *ctx;
    let eligible: Vec<_> = positions.iter().map(|pos| *pos == "MELEE").collect();
    if eligible.contains(&true) {
        effects.add_hook(ReviveOnExit::roll(
            10,
            eligible,
            "indomShip",
            (n(&p["base_prob"]), n(&p["prob_per_stack"])),
            if tier >= 2 { n(&p["sp"]) } else { 0.0 },
        ));
    }
    Ok(())
}
