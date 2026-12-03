use super::*;
pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context { p, .. } = *ctx;
    if s(&p["garrison_type"]) == "garrison_trigger_buff"
        && s(&p["garrison_trigger_buff_key"]) == "act3autochess_gar_effect_bondstackmax"
    {
        let id = s(&p["garrison_trigger_buff_garrison_key"]);
        return stack_max::register(ctx, id, &ctx.data["traits"][id]["params"], true, effects);
    }
    // The temporary layers were added before the bonds installed (`opening_temp_layers`).
    is_opening_temp(p)
}

fn is_opening_temp(p: &Value) -> bool {
    n(&p["bond_add_as_tmp"]) == 1.0
        && s(&p["garrison_type"]) == "garrison_add_bond"
        && s(&p["bond_type"]) == "bond_by_id"
        && s(&p["bond_add_type"]) == "by_count"
}

/// 烈夏 garrison_13 「<战斗开始时>使已激活的【乌萨斯】临时层数+4」: the client reads `bond_add_as_tmp`
/// (`AutoChessGarrisonManager._CalBondAddCountPerBond`) and adds temporary layers, which every bond effect then
/// reads as part of the bond's layer count. Applied before the bonds install so their opening values include it.
pub(crate) fn opening_temp_layers(
    player: &Value,
    definitions: &[&Value],
    data: &Value,
    layer_gains: bool,
    effects: &mut PlayerEffects,
) {
    if !layer_gains {
        return;
    }
    let mut seen = HashSet::new();
    for (i, unit) in definitions.iter().enumerate() {
        for trait_id in list(&unit["traits"]) {
            let id = s(trait_id);
            let record = &data["traits"][id];
            if !enabled(&record["active"])
                || !seen.insert((i, id))
                || s(&record["key"]) != "act3autochess_gar_event_battlestart"
            {
                continue;
            }
            let p = &record["params"];
            if !is_opening_temp(p) {
                continue;
            }
            let amount = n(&p["bond_add_count"]).floor().clamp(0.0, 1e4);
            if amount <= 0.0 {
                continue;
            }
            for bond in s(&p["bond_id"]).split(',').map(str::trim) {
                if positive_tier(&player["bonds"][bond]) > 0 {
                    effects.layers.add_temp(bond, amount);
                }
            }
        }
    }
}
