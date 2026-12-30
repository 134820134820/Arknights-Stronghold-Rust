use super::*;

fn chess(uid: u64, id: &str) -> Value {
    json!({"uid":uid,"kind":"chess","id":id,"items":[]})
}

fn at(mut piece: Value, row: i32, col: i32) -> Value {
    piece["row"] = json!(row);
    piece["col"] = json!(col);
    piece["dir"] = json!("RIGHT");
    piece
}

fn ask(live: &mut Live, req: &Value) -> Value {
    live.request(season(), req).unwrap()
}

fn confirm(req: &mut Value, frame: &Value, action: Value) {
    req["confirm"] = json!({"decision_id":frame["decision_id"],"action":action});
}

fn readback(live: &mut Live, req: &Value) -> Vec<String> {
    let project = json!({"op":"live_project","game_id":"test","seat":0,
        "decision_id":req["confirm"]["decision_id"],"action":req["confirm"]["action"]});
    serde_json::from_value(ask(live, &project)["readback"].clone()).unwrap()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_chest_does_not_change_the_terrain_under_it() {
    let mut live = Live::default();
    let mut req = prep();
    req["view"]["self"]["strategy"] = json!("band_treasure");
    req["view"]["self"]["command"] = json!({"lit":true});
    let frame = ask(&mut live, &req);
    let targets = |frame: &Value| {
        let rows = frame["observation"]["self"]["command"]["targets"].as_array().unwrap();
        rows.iter().any(|t| *t == json!({"row":9,"col":3}))
    };
    assert!(targets(&frame), "{frame}");
    let map = frame["observation"]["self"]["deployMap"].clone();
    let mut left = map.clone();
    left.as_array_mut().unwrap().retain(|t| !(t["row"] == 9 && t["col"] == 3));
    // The panel leaves out the tile that the chest takes.
    req["view"]["commandMarks"] = json!([{"enemyId":"enemy_9038_achest","row":9,"col":3,"persistent":true}]);
    req["view"]["self"]["deployMap"] = left.clone();
    let chest = ask(&mut live, &req);
    assert_eq!(chest["observation"]["self"]["deployMap"], left);
    assert!(!targets(&chest), "{chest}");
    req["view"]["commandMarks"] = json!([]);
    req["view"]["self"]["deployMap"] = Value::Null;
    req["verified"] = json!(["/commandMarks"]);
    let gone = ask(&mut live, &req);
    assert_eq!(gone["observation"]["self"]["deployMap"], map);
    assert!(targets(&gone), "{gone}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn worn_equipment_that_waits_to_merge_keeps_waiting() {
    let gear = "chess_item_1_06_e_a";
    let worn = |uid: u64, item: u64| {
        let mut piece = chess(uid, "chess_char_1_09_a");
        piece["items"] = json!([{"uid":item,"id":gear}]);
        piece
    };
    let mut live = Live::default();
    let mut req = prep();
    let me = &mut req["view"]["self"];
    me["strategy"] = json!("band_copy");
    me["command"] = json!({"lit":true,"usesLeft":1});
    me["board"] = json!([at(worn(1, 11), 9, 4)]);
    me["hand"] = json!([null, chess(3, "chess_char_1_01_a")]);
    let frame = ask(&mut live, &req);
    confirm(&mut req, &frame, json!(["useCommand", "aceffect_band_96", {"uid":1}]));
    let me = &mut req["view"]["self"];
    me["command"] = json!({"lit":false,"usesLeft":0});
    me["hand"][0] = worn(2, 12);
    let copied = ask(&mut live, &req);
    assert_eq!(copied["status"], "confirmed", "{copied}");
    // Selling the copy hands its equipment back, next to the one still worn.
    confirm(&mut req, &copied, json!(["sell", 2]));
    let sold = live.request(season(), &json!({"op":"live_project","game_id":"test","seat":0,
        "decision_id":copied["decision_id"],"action":["sell",2]})).unwrap();
    let board = sold["expected"]["self"]["board"].as_array().unwrap();
    assert_eq!(board[0]["items"][0]["id"], gear, "{sold}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_operator_whose_gain_was_not_seen_sells_at_its_fixed_price() {
    let mut req = prep();
    req["view"]["self"]["hand"] = json!([chess(1, "chess_char_2_21_a"), chess(2, "chess_char_4_05_a")]);
    let frame = ask(&mut Live::default(), &req);
    let hand = &frame["observation"]["self"]["hand"];
    assert_eq!((&hand[0]["sellPrice"], &hand[1]["sellPrice"]), (&json!(2.0), &json!(3.0)));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_operator_that_merges_or_acts_on_arrival_is_expected_of_a_random_draw() {
    // 【不稳定要素】 brings any operator of tier 2: the third copy of the one on the board, or one with a gift.
    let mut live = Live::default();
    let mut req = prep();
    req["view"]["round"] = json!(4);
    let me = &mut req["view"]["self"];
    me["strategy"] = json!("band_mess");
    me["command"] = json!({"lit":true,"usesLeft":1,"effectId":"aceffect_band_112"});
    me["shop"]["level"] = json!(3);
    me["board"] = json!([at(chess(2, "chess_char_2_07_a"), 9, 3), at(chess(3, "chess_char_2_07_a"), 9, 4)]);
    let frame = ask(&mut live, &req);
    confirm(&mut req, &frame, json!(["useCommand", "aceffect_band_112", {"uid":1}]));
    let open = readback(&mut live, &req).into_iter().collect();
    for path in ["/self/board", "/self/hand", "/self/temp", "/self/shop/offer"] {
        assert!(projection::overlaps(&open, path), "{path}: {open:?}");
    }
    let me = &mut req["view"]["self"];
    me["command"] = json!({"lit":false,"usesLeft":0,"effectId":"aceffect_band_112"});
    me["hand"] = json!([]);
    me["board"] = json!([at(chess(9, "chess_char_2_07_b"), 9, 3)]);
    me["shop"] = json!({"level":3,"upgradePrice":4,"frozen":null,"freeRefreshes":null,"refreshPrice":null,
        "slots":[],"offer":{"slots":[{"kind":"chess","id":"chess_char_4_01_a","price":0}]}});
    let read = ask(&mut live, &req);
    assert_eq!(read["status"], "confirmed", "{read}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_reward_that_may_complete_a_promotion_need_not_open_its_page() {
    // The third 桃金娘 can come with the glove, the scope or the tag that the reward brings, or not at all.
    let mut live = Live::default();
    let mut req = prep();
    req["view"]["round"] = json!(7);
    let me = &mut req["view"]["self"];
    me["strategy"] = json!("band_equipment");
    let board = [("1_05_b", 10, 6), ("1_06_b", 9, 4), ("1_08_a", 9, 5), ("1_08_a", 9, 9), ("1_10_a", 10, 5),
        ("1_14_b", 10, 4), ("1_20_b", 10, 3), ("2_14_a", 9, 3)];
    me["deployCap"] = json!(8);
    let units = board.iter().zip(1..);
    me["board"] = units.map(|((id, r, c), uid)| at(chess(uid, &format!("chess_char_{id}")), *r, *c)).collect();
    me["board"][1]["items"] = json!([{"uid":21,"id":"chess_item_3_02_e_a"}]);
    me["board"][6]["items"] = json!([{"uid":22,"id":"chess_item_1_02_e_a"},{"uid":23,"id":"chess_item_1_07_e_a"}]);
    let hand = ["1_04", "1_09", "1_10", "1_11", "2_02", "2_12"].iter().zip(9..);
    me["hand"] = hand.map(|(id, uid)| chess(uid, &format!("chess_char_{id}_a"))).collect();
    let slots = ["2_14", "2_06", "2_16"].map(|id| json!({"kind":"chess","id":format!("chess_char_{id}_a"),"price":0}));
    let mut stock = me["shop"].clone();
    stock["slots"] = json!([]);
    me["shop"] = json!({"level":1,"upgradePrice":4,"frozen":null,"freeRefreshes":null,"refreshPrice":null,
        "slots":[],"offer":{"source":"merge","slots":slots}});
    let frame = ask(&mut live, &req);
    confirm(&mut req, &frame, json!(["pickReward", 0]));
    let open = readback(&mut live, &req);
    assert!(open.contains(&"/self/shop/offer".to_owned()), "{open:?}");
    let me = &mut req["view"]["self"];
    me["shop"] = stock;
    me["hand"].as_array_mut().unwrap().push(chess(31, "chess_char_2_14_a"));
    me["temp"] = json!([{"uid":32,"kind":"item","id":"chess_item_2_10_e_a"}]);
    let read = ask(&mut live, &req);
    assert_eq!(read["status"], "confirmed", "{read}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_pick_that_starts_the_rest_leaves_the_hidden_state_of_what_came() {
    // 老鲤's third rest brings an operator of tier 2 and one of tier 4. 2_08 counts how often it was gained.
    let key = "garrison:upgrade:chess_char_2_08_a:SERVER_GAIN_FREE_REFRESH_UPGRADE_COUNT";
    for (gain, free) in [("chess_char_2_08_a", 1), ("chess_char_2_06_a", 0)] {
        let mut live = Live::default();
        let mut req = prep();
        req["view"]["round"] = json!(2);
        req["view"]["self"]["strategy"] = json!("band_lmlee");
        let frame = ask(&mut live, &req);
        let mut end = req.clone();
        end["view"] = json!({"round":2,"battle":true});
        confirm(&mut end, &frame, json!(["end"]));
        assert_eq!(ask(&mut live, &end)["status"], "confirmed");
        ask(&mut live, &json!({"op":"live_battle","game_id":"test","seat":0,"round":2,"result":{"leaks":0}}));
        let mut card = req.clone();
        card["view"] = json!({"round":3,"map":"act3autochess_m02","choice":{"kind":"card","order":[0],"idx":0,
            "family":"item","taken":[],"cards":[{"kind":"item","id":"chess_item_1_01_e_a"}]},"self":{"funds":15}});
        let page = ask(&mut live, &card);
        assert_eq!(page["status"], "read", "{page}");
        confirm(&mut req, &page, json!(["pickCard", 0]));
        let paths = readback(&mut live, &req);
        assert!(!paths.iter().any(|p| p == "/self/board"), "{paths:?}");
        for path in ["/self/hand", "/self/temp"] {
            assert!(paths.iter().any(|p| p == path), "{paths:?}");
        }
        req["view"]["round"] = json!(3);
        let me = &mut req["view"]["self"];
        me["funds"] = json!(15);
        me["temp"] = json!([{"uid":2,"kind":"item","id":"chess_item_1_01_e_a"}]);
        me["hand"] = json!([chess(1, "chess_char_1_01_a"), chess(3, gain), chess(4, "chess_char_4_05_a")]);
        me["shop"]["upgradePrice"] = json!(3);
        me["shop"]["freeRefreshes"] = json!(free);
        me["shop"]["refreshPrice"] = json!(1 - free);
        let rest = ask(&mut live, &req);
        assert_eq!(rest["status"], "confirmed", "{rest}");
        let counters = &live.book.as_ref().unwrap().player.counters;
        assert_eq!(counters.contains_key(key), free == 1, "{gain}: {counters:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_draw_among_the_active_bonds_leaves_every_one_of_them_open() {
    let mut live = Live::default();
    ask(&mut live, &prep());
    let mut game = live.current.unwrap().game;
    let active = ["steadShip", "swiftShip"];
    for id in active {
        let mut bond = game.players[0].bonds.values().next().unwrap().clone();
        bond.active = true;
        game.players[0].bonds.insert(id.into(), bond);
    }
    let mut alt = game.clone();
    alt.players[0].layers.insert(active[0].into(), 9.);
    let open = projection::open_layers(&game, &game, &[alt], 0);
    assert_eq!(open, active.iter().map(|id| format!("/self/bonds/{id}")).collect());
    assert!(projection::open_layers(&game, &game, &[game.clone()], 0).is_empty());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_rest_can_end_by_raising_a_bond_that_every_roll_misses() {
    for place in 0..9 {
        let mut live = Live::default();
        let mut req = prep();
        let mut ids = ["1_01", "1_02", "1_04", "1_05", "1_06", "1_13", "1_18", "1_20", "2_21", "3_11"].to_vec();
        ids.insert(place, "1_12");
        let cells = [(9, 3), (9, 4), (9, 5), (9, 6), (10, 3), (10, 4), (10, 5), (10, 6), (11, 3), (11, 4), (11, 5)];
        let me = &mut req["view"]["self"];
        me["strategy"] = json!("band_takecare");
        me["hand"] = json!([]);
        me["deployCap"] = json!(ids.len());
        let board = ids.iter().zip(cells).zip(1..);
        me["board"] = board.map(|((id, (r, c)), uid)| at(chess(uid, &format!("chess_char_{id}_a")), r, c)).collect();
        me["bonds"] = json!([{"bondId":"raidShip","layers":0}]);
        let frame = ask(&mut live, &req);
        assert!(live.current.as_ref().unwrap().game.players[0].bonds["raidShip"].active);
        confirm(&mut req, &frame, json!(["end"]));
        let open = readback(&mut live, &req);
        assert!(open.contains(&"/self/bonds/raidShip".to_owned()), "{place}: {open:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_rare_gift_requires_readback() {
    // 维娜 brings a hammer, occasionally a special one.
    let mut live = Live::default();
    let mut req = prep();
    let me = &mut req["view"]["self"];
    me["hand"] = json!([]);
    me["shop"]["level"] = json!(3);
    me["shop"]["slots"] = json!([{"kind":"chess","id":"chess_char_3_21_a","price":3}]);
    let frame = ask(&mut live, &req);
    confirm(&mut req, &frame, json!(["buy", 0]));
    let open = readback(&mut live, &req).into_iter().collect();
    assert!(projection::overlaps(&open, "/self/temp"), "{open:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn operators_in_hand_are_out_of_the_pool() {
    let mut live = Live::default();
    let mut req = prep();
    let me = &mut req["view"]["self"];
    me["strategy"] = json!("band_kazimier");
    me["funds"] = json!(20);
    me["shop"]["level"] = json!(1);
    me["shop"]["slots"] = json!([]);
    let elites = |n: u64| (1..=n).map(|uid| chess(uid, "chess_char_1_04_b")).collect::<Vec<_>>();
    me["hand"] = json!([elites(3), vec![chess(8, "chess_char_1_04_a"), chess(9, "chess_char_1_04_a")]].concat());
    me["command"] = json!({"lit":true,"effectId":"aceffect_band_62"});
    let frame = ask(&mut live, &req);
    confirm(&mut req, &frame, json!(["useCommand", "aceffect_band_62", {}]));
    let me = &mut req["view"]["self"];
    me["funds"] = json!(14);
    me["hand"] = json!(elites(4));
    me["shop"]["offer"] = json!({"slots":[{"kind":"chess","id":"chess_char_2_05_a","price":0}]});
    me["command"]["lit"] = json!(false);
    let read = ask(&mut live, &req);
    assert_eq!(read["status"], "confirmed", "{read}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chained_draw_can_merge_any_gift_with_equipment_on_the_board() {
    for gear in ["chess_item_1_04_e_a", "chess_item_2_10_e_a", "chess_item_3_02_e_a"] {
        let mut req = prep();
        req["view"]["round"] = json!(4);
        let me = &mut req["view"]["self"];
        me["strategy"] = json!("band_mess");
        me["command"] = json!({"lit":true,"usesLeft":1,"effectId":"aceffect_band_112"});
        me["shop"]["level"] = json!(3);
        me["board"] = json!([at(chess(2, "chess_char_2_22_a"), 9, 4)]);
        me["board"][0]["items"] = json!([{"uid":3,"id":gear}]);
        expect_worn_merge(&projection_for(&req, json!(["useCommand", "aceffect_band_112", {"uid":1}])));
    }
}

fn projection_for(page: &Value, action: Value) -> Value {
    let mut live = Live::default();
    let frame = ask(&mut live, page);
    assert_eq!(frame["status"], "read", "{frame}");
    assert!(frame["legal"].as_array().unwrap().contains(&action), "{action}");
    ask(&mut live, &json!({"op":"live_project","game_id":"test","seat":0,
        "decision_id":frame["decision_id"],"action":action}))
}

fn expect_worn_merge(plan: &Value) {
    let paths = plan["readback"].as_array().unwrap();
    for path in ["/self/board", "/self/temp"] {
        assert!(paths.contains(&json!(path)), "{path} missing from {paths:?}");
        assert_eq!(plan["expected"].pointer(path), Some(&Value::Null), "{path}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn selling_ethan_reads_back_the_ration_worn_by_ebenholz() {
    let page = ration_sale_page();
    let uid = &page["view"]["self"]["hand"][0]["uid"];
    expect_worn_merge(&projection_for(&page, json!(["sell",uid])));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn buying_greyy_reads_back_the_glove_worn_by_hoolheyak() {
    let mut page = team_rest(11, 7, 7, json!([
        ["chess_char_4_18_a",10,4,[{"uid":42,"id":"chess_item_2_10_e_a"}]]]),
        json!([]));
    let me = &mut page["view"]["self"];
    me["shop"]["slots"][4] = json!({"kind":"chess","id":"chess_char_2_14_a","price":3});
    expect_worn_merge(&projection_for(&page, json!(["buy",4])));
}

fn worn_page(gear: &str) -> Value {
    let mut page = prep();
    let me = &mut page["view"]["self"];
    me["hand"] = json!([]);
    me["board"] = json!([at(chess(1, "chess_char_4_01_a"), 9, 4)]);
    me["board"][0]["items"] = json!([{"uid":2,"id":gear}]);
    me["shop"]["level"] = json!(3);
    page
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn promotion_pick_that_gives_random_gear_reads_back_the_wearer() {
    let mut page = worn_page("chess_item_1_01_e_a");
    let slots = ["3_21", "3_02", "3_08"].map(|id| json!({"kind":"chess","id":format!("chess_char_{id}_a"),"price":0}));
    page["view"]["self"]["shop"]["offer"] = json!({"source":"merge","slots":slots});
    expect_worn_merge(&projection_for(&page, json!(["pickReward",0])));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_fixed_gift_predicts_the_merge_even_if_it_opens_a_random_reward() {
    for extra_reward in [false, true] {
        let mut page = worn_page("chess_item_3_04_e_a");
        let me = &mut page["view"]["self"];
        if extra_reward {
            me["strategy"] = json!("band_equipment");
        }
        me["shop"]["slots"] = json!([{"kind":"chess","id":"chess_char_3_02_a","price":3}]);
        let plan = projection_for(&page, json!(["buy",0]));
        let paths = plan["readback"].as_array().unwrap();
        let checks = plan["checks"].as_array().unwrap();
        for path in ["/self/board", "/self/temp"] {
            assert!(!paths.contains(&json!(path)), "extra reward {extra_reward}: {paths:?}");
            assert!(checks.contains(&json!(path)), "{checks:?}");
        }
        let after = &plan["expected"]["self"];
        assert_eq!(after["board"][0]["uid"], 1);
        assert_eq!(after["board"][0]["items"], json!([]));
        assert!(after["temp"].as_array().unwrap().iter().any(|x| x["id"] == "chess_item_3_04_e_b"));
        if extra_reward {
            assert!(paths.iter().any(|p| p.as_str().unwrap().starts_with("/self/shop/offer")));
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_purchase_threshold_can_add_a_random_item_without_a_gift_on_the_buyer() {
    let mut page = worn_page("chess_item_1_01_e_a");
    let me = &mut page["view"]["self"];
    me["strategy"] = json!("band_victoria");
    me["shop"]["slots"] = json!([{"kind":"chess","id":"chess_char_1_05_a","price":2}]);
    let mut live = Live::default();
    ask(&mut live, &page);
    let reading = live.current.as_mut().unwrap();
    let action = json!(["buy",0]);
    let first = reading.project(&action).unwrap();
    assert_eq!(first["expected"]["self"]["board"][0]["items"][0]["id"], "chess_item_1_01_e_a");
    reading.game.players[0].counters.insert("command:buy:aceffect_band_66".into(), json!(2));
    let on_threshold = reading.project(&action).unwrap();
    expect_worn_merge(&on_threshold);
    assert!(on_threshold["expected"]["self"]["hand"].is_array());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn refresh_only_reads_back_inventory_when_it_also_grants_a_piece() {
    let mut page = worn_page("chess_item_1_01_e_a");
    page["view"]["self"]["strategy"] = json!("band_bond");
    let mut live = Live::default();
    ask(&mut live, &page);
    let reading = live.current.as_mut().unwrap();
    let action = json!(["refresh"]);
    let first = reading.project(&action).unwrap();
    assert!(first["expected"]["self"]["board"].is_array(), "{first}");
    reading.game.players[0].round.insert("refreshes".into(), json!(3));
    let plan = reading.project(&action).unwrap();
    let paths = plan["readback"].as_array().unwrap();
    assert!(paths.contains(&json!("/self/hand")), "{paths:?}");
    assert!(!paths.contains(&json!("/self/board")), "{paths:?}");

    let me = &mut page["view"]["self"];
    me["board"] = json!([at(chess(1, "chess_char_1_18_a"), 9, 3)]);
    me["hand"] = json!([chess(2, "chess_char_1_18_a")]);
    let mut live = Live::default();
    ask(&mut live, &page);
    let reading = live.current.as_mut().unwrap();
    reading.game.players[0].round.insert("refreshes".into(), json!(3));
    let plan = reading.project(&action).unwrap();
    assert!(plan["readback"].as_array().unwrap().contains(&json!("/self/board")), "{plan}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn copying_or_retriggering_an_operator_can_give_another_item() {
    for (band, effect) in [("band_gain", "aceffect_band_97"), ("band_copy", "aceffect_band_96")] {
        let mut page = worn_page("chess_item_1_01_e_a");
        let me = &mut page["view"]["self"];
        me["strategy"] = json!(band);
        me["command"] = json!({"lit":true,"usesLeft":1,"effectId":effect});
        me["hand"] = json!([chess(3, "chess_char_3_21_a")]);
        expect_worn_merge(&projection_for(&page, json!(["useCommand",effect,{"uid":3}])));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_item_drawing_an_operator_can_change_worn_gear() {
    for (id, carrier, can_merge) in [
        ("chess_item_2_06_e_a", "chess_char_3_21_a", false),
        ("chess_item_2_06_e_a", "chess_char_1_05_a", true),
        ("chess_item_5_03_e_a", "chess_char_3_21_a", true),
    ] {
        let mut page = worn_page("chess_item_1_01_e_a");
        page["view"]["self"]["hand"] = json!([chess(3, carrier), {"uid":4,"kind":"item","id":id}]);
        let plan = projection_for(&page, json!(["equip",4,3]));
        let paths = plan["readback"].as_array().unwrap();
        assert!(paths.contains(&json!("/self/hand")), "{paths:?}");
        if can_merge {
            expect_worn_merge(&plan);
        } else {
            assert!(!paths.contains(&json!("/self/board")), "{paths:?}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_third_copy_verifies_the_elite_and_only_draws_the_prizes() {
    let mut page = prep();
    let me = &mut page["view"]["self"];
    me["board"] = json!([at(chess(2, "chess_char_1_01_a"), 9, 3)]);
    me["shop"]["slots"][0]["id"] = json!("chess_char_1_01_a");
    let plan = projection_for(&page, json!(["buy",0]));
    let paths = plan["readback"].as_array().unwrap();
    assert!(paths.contains(&json!("/self/shop/offer/slots")), "{paths:?}");
    assert!(!paths.contains(&json!("/self/board")), "{paths:?}");
    assert!(plan["checks"].as_array().unwrap().contains(&json!("/self/board")));
    assert_eq!(plan["expected"]["self"]["board"][0]["id"], "chess_char_1_01_b");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn random_gear_cannot_consume_an_unrelated_worn_item() {
    let mut page = worn_page("chess_item_1_01_e_a");
    page["view"]["self"]["shop"]["slots"] = json!([{"kind":"chess","id":"chess_char_2_14_a","price":2}]);
    let plan = projection_for(&page, json!(["buy",0]));
    let paths = plan["readback"].as_array().unwrap();
    assert!(paths.contains(&json!("/self/temp")), "{paths:?}");
    assert!(!paths.contains(&json!("/self/board")), "{paths:?}");
    assert_eq!(plan["expected"]["self"]["board"][0]["items"][0]["id"], "chess_item_1_01_e_a");
}

fn restore(live: &mut Live) {
    let saved = ask(live, &json!({"op":"live_export","game_id":"test"}));
    *live = Live::default();
    ask(live, &json!({"op":"live_import","game_id":"test","snapshot":saved["snapshot"]}));
}

fn conflict_at(live: &mut Live, req: &Value, path: &str) {
    let bad = ask(live, req);
    assert_eq!(bad["status"], "conflict", "{path}: {}", bad["issues"]);
    assert!(bad["issues"].as_array().unwrap().iter().any(|i| i["path"] == path), "{bad}");
}

fn tea_pick(pending: bool) -> (Live, Value) {
    let mut live = Live::default();
    let mut page = prep();
    page["view"]["round"] = json!(8);
    page["view"]["map"] = json!("act3autochess_m04");
    let me = &mut page["view"]["self"];
    me["strategy"] = json!("band_bonus");
    me["shop"]["level"] = json!(4);
    me["shop"]["upgradePrice"] = json!(12);
    me["lp"] = json!(12);
    me["board"] = [
        (32, "4_01_a", 11, 3), (28, "4_18_a", 11, 4), (18, "2_11_a", 11, 5),
        (12, "1_17_b", 10, 3), (27, "1_09_b", 10, 4), (30, "3_02_b", 10, 5),
        (17, "2_01_a", 9, 3), (29, "4_24_a", 9, 4),
    ].into_iter().map(|(uid, id, row, col)| at(chess(uid, &format!("chess_char_{id}")), row, col)).collect();
    me["board"][2]["items"] = json!([{"uid":26,"id":"chess_item_4_09_e_b"},{"uid":31,"id":"chess_item_3_04_e_b"}]);
    me["hand"] = json!([null,null,null,null,null,chess(4,"chess_char_1_19_a"),null,chess(2,"chess_char_1_19_a")]);
    me["hand"][7]["items"] = json!([{"uid":21,"id":"chess_item_3_04_e_b"},{"uid":33,"id":"chess_item_2_04_e_a"}]);
    let first = ask(&mut live, &page);
    assert_eq!(first["status"], "read");
    ask(&mut live, &json!({"op":"live_battle","game_id":"test","seat":0,"round":8,"result":{"leaks":0}}));
    if pending {
        live.book.as_mut().unwrap().unread.extend(gear::AREAS.map(String::from));
        restore(&mut live);
    }
    let mut card = page.clone();
    card["view"] = json!({"round":9,"map":"act3autochess_m04","self":{"funds":11},
        "choice":{"kind":"card","order":[0],"idx":0,"family":"bounty","taken":[],
        "cards":[{"kind":"bounty","id":"enemyeffect_b_1"},{"kind":"bounty","id":"enemyeffect_b_3"},
                 {"kind":"bounty","id":"enemyeffect_b_14"}]}});
    card["verified"] = json!(["/self/funds"]);
    let choice = ask(&mut live, &card);
    assert_eq!(choice["status"], "read", "{choice}");
    confirm(&mut page, &choice, json!(["pickCard",1]));
    let paths = readback(&mut live, &page);
    assert!(paths.iter().any(|x| x == "/self/hand") && !paths.iter().any(|x| x == "/self/board"));
    page["view"]["round"] = json!(9);
    let me = &mut page["view"]["self"];
    me["funds"] = json!(11);
    me["shop"]["upgradePrice"] = json!(11);
    me["hand"][7]["items"].as_array_mut().unwrap().pop();
    me["temp"] = json!([null,null,null,null,{"uid":34,"kind":"item","id":"chess_item_2_04_e_b"}]);
    (live, page)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn arrival_after_pick_checks_wearer_and_accepts_the_corrected_page() {
    check_tea(false);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn arrival_after_pick_resolves_inventory_unread_at_the_battle() {
    check_tea(true);
}

fn check_tea(pending: bool) {
    let (mut live, good) = tea_pick(pending);
    let mut stale = good.clone();
    let items = stale["view"]["self"]["hand"][7]["items"].as_array_mut().unwrap();
    items.push(json!({"uid":33,"id":"chess_item_2_04_e_a"}));
    conflict_at(&mut live, &stale, "/self/hand");
    assert_eq!(ask(&mut live, &good)["status"], "confirmed");

    restore(&mut live);
    stale["confirm"] = Value::Null;
    conflict_at(&mut live, &stale, "/self/hand");
    let mut reread = good;
    reread["confirm"] = Value::Null;
    assert_eq!(ask(&mut live, &reread)["status"], "read");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn arrival_after_pick_checks_the_board_and_its_gear() {
    let (mut live, good) = tea_pick(false);
    let mut missing = good.clone();
    missing["view"]["self"]["board"].as_array_mut().unwrap().remove(0);
    conflict_at(&mut live, &missing, "/self/board");
    let mut undressed = good.clone();
    undressed["view"]["self"]["board"][2]["items"] = json!([]);
    conflict_at(&mut live, &undressed, "/self/board");
    assert_eq!(ask(&mut live, &good)["status"], "confirmed");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn arrival_after_pick_cannot_lose_the_new_item() {
    let (mut live, good) = tea_pick(false);
    let mut missing = good.clone();
    missing["view"]["self"]["temp"][4] = Value::Null;
    conflict_at(&mut live, &missing, "/self/temp");
    let read = ask(&mut live, &good);
    assert_eq!(read["status"], "confirmed", "{}", read["issues"]);
}

fn pending_end(resume: bool) {
    let mut live = Live::default();
    let mut page = prep();
    let me = &mut page["view"]["self"];
    me["hand"] = json!([]);
    me["board"] = json!([at(chess(1,"chess_char_6_07_a"),10,5)]);
    me["board"][0]["items"] = json!([{"uid":2,"id":"chess_item_1_01_e_a"}]);
    let frame = ask(&mut live, &page);
    let mut end = page.clone();
    end["view"] = json!({"battle":true,"round":1});
    confirm(&mut end, &frame, json!(["end"]));
    assert_eq!(ask(&mut live, &end)["status"], "confirmed");
    live.book.as_mut().unwrap().unread.extend(gear::AREAS.map(String::from));
    ask(&mut live, &json!({"op":"live_battle","game_id":"test","seat":0,"round":1,
        "result":{"leaks":0,"layerGains":{},"unitsEnd":[],"tempLayerGains":{}}}));
    if resume {
        restore(&mut live);
    }
    page["view"]["round"] = json!(2);
    page["verified"] = json!(["/self/funds", "/self/shop/upgradePrice"]);
    page["view"]["self"]["temp"] = json!([{"uid":3,"kind":"item","id":"chess_item_1_01_e_b"}]);
    conflict_at(&mut live, &page, "/self/board");
    page["view"]["self"]["board"][0]["items"] = json!([]);
    let good = ask(&mut live, &page);
    assert_eq!(good["status"], "read", "{}", good["issues"]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn arrival_after_end_checks_unread_gear() {
    pending_end(false);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn arrival_after_resume_checks_unread_gear() {
    pending_end(true);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn arrival_after_sale_cannot_leave_a_plain_ration_in_the_merged_slot() {
    let mut live = Live::default();
    let mut page = ration_sale_page();
    page["view"]["self"]["board"][0]["items"] = json!([]);
    page["view"]["self"]["temp"][4] = json!({"uid":16,"kind":"item","id":"chess_item_3_04_e_a"});
    sell(&mut live, &mut page, 0);
    page["view"]["self"]["hand"][0] = chess(27, "chess_char_3_02_a");
    conflict_at(&mut live, &page, "/self/temp");
    page["view"]["self"]["temp"][4] = json!({"uid":28,"kind":"item","id":"chess_item_3_04_e_b"});
    let good = ask(&mut live, &page);
    assert_eq!(good["status"], "confirmed", "{}", good["issues"]);
}

fn ration_sale_page() -> Value {
    team_rest(7, 0, 7, json!([
        ["chess_char_4_01_a",11,4,[{"id":"chess_item_3_04_e_a","uid":16}]]]),
        json!(["chess_char_3_18_a"]))
}
