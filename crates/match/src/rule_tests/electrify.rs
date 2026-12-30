use super::{game, season};
use crate::{gamedata::GameData, match_state::Match};
use serde_json::{Value, json};
use std::sync::Arc;

fn shelf(gd: &Arc<GameData>, ids: &[&str]) -> (Match, Value) {
    let mut m = game(gd.clone());
    m.players[0].shop.slots = ids
        .iter()
        .map(|id| json!({"kind":"item","id":id,"basePrice":1,"frozen":false,"sold":false}))
        .collect();
    let skill = gd.command_skill("aceffect_band_86").unwrap().clone();
    assert_eq!(skill["targetFilterType"], "EQUIP");
    (m, skill)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn electrify_refuses_equipment_that_is_destroyed_as_it_is_equipped() {
    let gd = season();
    let (m, skill) = shelf(&gd, &[
        "chess_item_5_02_e_a", // 信标
        "chess_item_1_03_e_a", // 盟约之币
        "chess_item_5_04_e_b", // 博士投影, elite: destroyed at once
        "chess_item_5_04_e_a", // 博士投影: worn until the next round starts
        "chess_item_1_01_e_a", // 维式重锤
    ]);
    assert_eq!(m.command_targets(0, &skill), [json!({"slot":3}), json!({"slot":4})]);
}
