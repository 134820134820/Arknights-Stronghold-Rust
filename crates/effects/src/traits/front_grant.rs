use super::*;

/// The piece on the tile ahead of the opening piece `unit`.
fn front_piece(player: &Value, unit: usize) -> Option<usize> {
    let units = list(&player["units"]);
    let host = &units[unit];
    let (dr, dc) = match s(&host["dir"]) {
        "UP" => (1., 0.),
        "DOWN" => (-1., 0.),
        "LEFT" => (0., -1.),
        _ => (0., 1.),
    };
    let (row, col) = (n(&host["row"]) + dr, n(&host["col"]) + dc);
    units
        .iter()
        .position(|a| s(&a["kind"]) == "chess" && n(&a["row"]) == row && n(&a["col"]) == col)
}

fn given_layer_bonus<'a>(data: &'a Value, id: &str) -> Option<&'a Value> {
    let given = s(&data["traits"][id]["params"]["give_garrison_id"]);
    let row = &data["traits"][given];
    (row["key"] == "act3autochess_gar_effect_ex_bond_cnt" && enabled(&row["active"])).then(|| &row["params"])
}

/// The extra layers the opening piece `unit` has been given, before the garrisons are installed.
pub(super) fn layer_bonus_from_behind(player: &Value, definitions: &[&Value], data: &Value, unit: usize) -> f64 {
    definitions
        .iter()
        .enumerate()
        .flat_map(|(giver, row)| list(&row["traits"]).iter().map(move |id| (giver, s(id))))
        .filter(|&(giver, id)| {
            matches!(id, "garrison_114_a" | "garrison_114_b")
                && enabled(&data["traits"][id]["active"])
                && front_piece(player, giver) == Some(unit)
        })
        .filter_map(|(_, id)| given_layer_bonus(data, id))
        .map(|p| n(&p["extra_cnt"]))
        .sum()
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    if ctx.id == "garrison_79_b" {
        return super::add_bond::apply(ctx, effects);
    }
    if matches!(ctx.id, "garrison_114_a" | "garrison_114_b") {
        let Some(p) = given_layer_bonus(ctx.data, ctx.id) else {
            return false;
        };
        return front_piece(ctx.player, ctx.i)
            .is_none_or(|unit| super::gain_buff::register_layer_bonus(effects, unit, p));
    }
    if !matches!(ctx.id, "garrison_122_a" | "garrison_122_b") {
        return false;
    }
    let Some(unit) = front_piece(ctx.player, ctx.i) else {
        return true;
    };
    let input = &ctx.player["units"][unit];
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
