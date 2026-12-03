use super::*;

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    if ctx.id == "garrison_79_b" {
        return super::add_bond::apply(ctx, effects);
    }
    if matches!(ctx.id, "garrison_114_a" | "garrison_114_b") {
        let child = s(&ctx.p["give_garrison_id"]);
        let row = &ctx.data["traits"][child];
        return row["key"] == "act3autochess_gar_effect_ex_bond_cnt"
            && enabled(&row["active"])
            && super::gain_buff::register_layer_bonus(effects, ctx.i, child, &row["params"], true);
    }
    if !matches!(ctx.id, "garrison_122_a" | "garrison_122_b") {
        return false;
    }
    let units = list(&ctx.player["units"]);
    let host = &units[ctx.i];
    let (dr, dc) = match s(&host["dir"]) {
        "UP" => (1., 0.),
        "DOWN" => (-1., 0.),
        "LEFT" => (0., -1.),
        _ => (0., 1.),
    };
    let (row, col) = (n(&host["row"]) + dr, n(&host["col"]) + dc);
    let Some((unit, input)) = units
        .iter()
        .enumerate()
        .find(|(_, a)| s(&a["kind"]) == "chess" && n(&a["row"]) == row && n(&a["col"]) == col)
    else {
        return true;
    };
    let id = s(&ctx.p["give_garrison_id"]);
    let record = &ctx.data["traits"][id];
    match s(&record["key"]) {
        "act1autochess_gar_event_useskill" => {
            super::skill_layers::register(effects, unit, id, &record["params"], input);
        }
        _ => return false,
    }
    true
}
