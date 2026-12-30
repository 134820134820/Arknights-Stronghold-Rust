use super::*;
use crate::{flow::phases::Flow, match_state::Phase, player::acquire::ItemGain};
use simcore::field::FieldInput;

const EQUIPMENT: &str = "aceffect_band_78";
const MEDICAL: &str = "aceffect_band_61";

fn prep(raw: Arc<Value>, bands: &[&str]) -> Match {
    let gd = Arc::new(GameData::new(raw, "mode_multi_normal"));
    let seats: Vec<Seat> = (0..bands.len())
        .map(|seat| {
            serde_json::from_value(json!({"playerId":format!("p{seat}"),"seat":seat})).unwrap()
        })
        .collect();
    let mut game = Match::new(gd, MatchOptions { seed: 681 }, seats).unwrap();
    game.state.phase = Phase::Prep;
    game.state.round = 10;
    game.state.stage_id = Some("act3autochess_m01".into());
    game.state.wave = json!({
        "templateId":null,"spawns":[],"routes":[{"start":[9,5],"end":[9,2]}],
        "extraRoutes":[],"timeLimit":2,"overrides":{},"entries":{},"actions":[]
    })
    .into();
    for (seat, band) in bands.iter().enumerate() {
        game.players[seat].band_id = Some((*band).into());
        game.players[seat].shop.level = 4;
        game.players[seat].funds = 20.;
        let piece = chess(&mut game, "chess_char_1_04_a");
        game.players[seat].board.push(("9,4".into(), piece));
        game.begin_command_prep(seat);
        game.recompute_player(seat);
    }
    game
}

fn draft(game: &mut Match, seat: usize, effect: &str) {
    for _ in 0..512 {
        assert!(game.open_skill_change_draft(seat, "skill_change_1"));
        let draft = &game.players[seat].command_drafts[0];
        if let Some(choice) = crate::array(&draft["cards"])
            .iter()
            .position(|id| id == effect)
        {
            let id = draft["id"].as_str().unwrap().to_owned();
            game.pick_command_draft(seat, &id, choice).unwrap();
            assert_eq!(game.players[seat].command["currentEffectId"], effect);
            return;
        }
        game.players[seat].command_drafts.clear();
    }
    panic!("{effect} never appeared in the command draft");
}

fn field(mut game: Match, seat: usize) -> FieldInput {
    game.state.phase = Phase::Lobby;
    let mut flow = Flow::new(game).unwrap();
    flow.game.state.phase = Phase::Prep;
    flow.finish_prep().unwrap();
    flow.specs.remove(seat)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn real_command_draft_changes_map_source_without_changing_opening_strategy() {
    let raw = release().raw().clone();
    let pack = &release().pack;
    let mut game = prep(
        raw,
        &[
            "band_equipment",
            "band_equipment",
            "band_equipment",
            "band_equipment",
        ],
    );
    assert_eq!(game.players[1].command["currentEffectId"], EQUIPMENT);
    assert!(game.map_commands().is_empty());

    draft(&mut game, 1, MEDICAL);
    let golden_in_hand = chess(&mut game, "chess_char_1_04_b");
    game.players[1].hand[0] = Some(golden_in_hand);
    let golden_item = game.state.new_piece(PieceKind::Item, "chess_item_1_01_e_b");
    game.players[1].board.push(("9,6".into(), golden_item));
    let offered = field(game.clone(), 0);
    let p = &offered.players()[0];
    assert_eq!(p["commandEffectId"], EQUIPMENT);
    assert_eq!(p["bandId"], "band_equipment");
    assert_eq!(
        p["contentInfo"]["mapCommands"],
        json!([
            {"seat":1,"bandId":"band_equipment","effectId":MEDICAL,"goldenChess":0}
        ])
    );
    offered.prepare(pack).unwrap().build().unwrap();

    let mut eliminated = game.clone();
    eliminated.players[1].alive = false;
    assert!(eliminated.map_commands().is_empty());
    draft(&mut game, 1, EQUIPMENT);
    assert_eq!(game.players[1].band_id.as_deref(), Some("band_equipment"));
    let withdrawn = field(game, 0);
    assert!(crate::array(&withdrawn.players()[0]["contentInfo"]["mapCommands"]).is_empty());
    withdrawn.prepare(pack).unwrap().build().unwrap();
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn equipment_command_replaces_two_slots_and_promotes_once_per_round() {
    let raw = release().raw().clone();
    let mut game = prep(raw, &["band_equipment"]);
    let item = "chess_item_1_01_e_a";
    let funds = game.players[0].funds;
    game.roll_shop(0, true);
    let first_item_slot = game.gd.shop_slots(4)["chess"].as_u64().unwrap() as usize;
    game.set_shop_slot(0, first_item_slot, "item", Some(item), None, None);
    for _ in 0..2 {
        let before = game.players[0].shop.slots[first_item_slot]["id"].clone();
        game.use_command(0, EQUIPMENT, &json!({})).unwrap();
        let after = &game.players[0].shop.slots[first_item_slot];
        assert_eq!(after["kind"], "item");
        assert_ne!(after["id"], before);
        assert_eq!(game.players[0].funds, funds);
    }
    assert!(game.use_command(0, EQUIPMENT, &json!({})).is_err());
    assert_eq!(game.players[0].funds, funds);

    let merge = |game: &mut Match| {
        let prior = crate::number(&game.players[0].stats["itemMerges"]);
        for _ in 0..3 {
            game.acquire_item(
                0,
                item,
                ItemGain {
                    displayed: true,
                    ..Default::default()
                },
            )
            .unwrap();
            if crate::number(&game.players[0].stats["itemMerges"]) == prior + 1. {
                return;
            }
        }
        panic!("equipment did not merge");
    };
    game.emit_effect(
        0,
        "onMerge",
        json!({"kind":"chess","baseId":"chess_char_1_04_a"}),
    );
    assert!(game.players[0].offers.is_empty());
    assert!(!game.players[0].round.contains_key("command:equip"));
    merge(&mut game);
    let offers = &game.players[0].offers;
    assert_eq!(offers.len(), 1);
    let slots = crate::array(&offers[0]["slots"]);
    assert_eq!(slots.len(), 3);
    assert!(
        slots
            .iter()
            .all(|slot| slot["price"] == 0 && slot["kind"] == "item")
    );
    assert_eq!(
        slots
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
    merge(&mut game);
    assert_eq!(game.players[0].offers.len(), 1);
    game.pick_reward(0, 0).unwrap();
    assert!(game.pick_reward(0, 1).is_err());
    assert_eq!(game.players[0].funds, funds);

    game.state.round += 1;
    game.start_player_round(0, game.state.round);
    game.begin_command_prep(0);
    merge(&mut game);
    assert_eq!(game.players[0].offers.len(), 1);
    assert_eq!(game.command_view(0)["reason"], "specialRecruit");
    let before = game.players[0].funds;
    assert!(game.use_command(0, EQUIPMENT, &json!({})).is_err());
    assert_eq!(game.players[0].funds, before);
    game.pick_reward(0, 0).unwrap();

    draft(&mut game, 0, MEDICAL);
    game.state.round += 1;
    game.start_player_round(0, game.state.round);
    game.begin_command_prep(0);
    merge(&mut game);
    assert!(game.players[0].offers.is_empty());
}

// A replaced operator slot thaws while the rest of a frozen shop stays frozen, so only the new card is rerolled.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn swapped_shop_operator_is_not_frozen_with_the_rest_of_the_shop() {
    let mut game = prep(release().raw().clone(), &["band_transfer"]);
    game.roll_shop(0, true);
    game.freeze(0).unwrap();
    let frozen = |game: &Match| -> Vec<bool> {
        game.players[0].shop.slots.iter().filter(|s| !s.is_null()).map(|s| s["frozen"] == true).collect()
    };
    assert!(frozen(&game).iter().all(|&f| f));
    let target = game.command_view(0)["targets"][0].clone();
    assert_eq!(target["slot"], 0, "{target}");
    game.use_command(0, "aceffect_band_92", &target).unwrap();
    let after = frozen(&game);
    assert!(!after[0] && after[1..].iter().all(|&f| f), "{after:?}");
    game.clear_unfrozen_shop(0);
    let slots = &game.players[0].shop.slots;
    assert!(slots[0].is_null() && !slots[1].is_null());
}
