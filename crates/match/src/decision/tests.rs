use super::*;
use crate::{
    flow::phases::{Boundary, Flow},
    gamedata::GameData,
    match_state::MatchOptions,
    player_state::{PieceKind, Seat},
};
use simcore_season::Season;
use std::{path::Path, sync::Arc};

fn seats(n: usize) -> Vec<Seat> {
    (0..n)
        .map(|i| {
            serde_json::from_value(json!({"playerId":format!("private-{i}"),"seat":i})).unwrap()
        })
        .collect()
}

fn game() -> Match {
    let gd = Arc::new(GameData::new(
        Arc::new(json!({
            "config":{"version":{"family":"regulation","rules":{"equipHand":true}},
                "timers":{"enterSteps":[{"step":"CUSTOM_CHECK"}]},"diyBringLimits":{"1":1}},
            "chess":{"unit":{"tier":1,"visible":true,"equipSlotNum":1,"position":"MELEE"}},
            "bands":{
                "a":{"id":"a","skills":[{"effectId":"locked","type":"NONE"}]},
                "b":{"id":"b","skills":[{"effectId":"bonus","type":"ACTIVE",
                    "targetType":"NO_TARGET","availType":"ROUND_RESET","availCount":1,"cost":2,
                    "buffs":[{"key":"skill_gain_gold_cd_by_gold","bb":{"mingold":3,"maxgold":5}}]}]}
            },
            "items":{"first":{"itemType":"EQUIP"},"second":{"itemType":"EQUIP"}},
            "enemies":{"mob":{"enemyKey":"mob"}}
        })),
        "mode_multi_normal",
    ));
    let mut game = Match::new(gd, MatchOptions { seed: 429172 }, seats(2)).unwrap();
    game.state.phase = Phase::Prep;
    game.state.round = 1;
    game
}

fn preparation(game: &Match) -> Value {
    view(game, 0, DecisionKind::Prep).unwrap()
}

#[test]
fn default_maps_are_shared_but_each_seat_and_fork_keeps_its_own_overrides() {
    let g = game();
    let before = g.deploy_map_for(&g.players[0], None);
    let (&(cell, _), _) = before.split_first().unwrap();
    let mut copy = g.clone();
    copy.players[0].tile_overrides[crate::board::tile_key(cell)] = json!("none");
    assert!(
        !copy
            .deploy_map_for(&copy.players[0], None)
            .iter()
            .any(|&(t, _)| t == cell)
    );
    assert_eq!(copy.deploy_map_for(&copy.players[1], None), before);
    assert_eq!(g.deploy_map_for(&g.players[0], None), before);
    for field in crate::board::DEPLOY_FIELDS {
        let p = &g.players[0];
        let stage = g.state.stage_id.as_deref().and_then(|id| g.gd.stage(id));
        let uncached =
            crate::board::build_deploy_map(stage, &p.device_overrides, &p.tile_overrides, field);
        assert_eq!(g.deploy_map_for(p, Some(field)), uncached);
    }
}

#[test]
fn phase_names_are_shared_by_the_adapters() {
    for name in ["bond", "info", "band", "diy", "card", "prep"] {
        assert_eq!(name.parse::<DecisionKind>().unwrap().as_str(), name);
    }
    assert!("".parse::<DecisionKind>().is_err());
}

#[test]
fn visible_facts_cannot_see_rng_or_other_seats_inventory() {
    let mut g = game();
    let a = preparation(&g);
    assert_eq!(a["observation"]["allies"][0]["seat"], 1);
    assert!(!a.to_string().contains("private-"));
    g.state.seed += 1;
    g.rng.shop.draw();
    g.state.hidden_boss_id = Some("hidden boss".into());
    g.players[0]
        .deferred
        .insert("unknown".into(), json!("secret"));
    g.players[1].hand[0] = Some(g.state.new_piece(PieceKind::Chess, "ally secret"));
    g.players[1].shop.slots.push(json!({"id":"ally secret"}));
    g.players[1].funds = 900.;
    assert_eq!(a, preparation(&g));
    g.players[1].lp = 10.;
    assert_eq!(preparation(&g)["observation"]["allies"][0]["lp"], 10.);
    assert!(view(&g, 2, DecisionKind::Prep).is_err());
    assert!(view(&g, 0, DecisionKind::Band).is_err());
}

#[test]
fn a_command_mark_identifies_the_equipment_it_spent() {
    use serde_json::Value;
    let marks = [
        json!({"id":7,"round":1,"tag":"eff_band24","itemId":"gear"}),
        json!({"id":8,"round":1,"uid":1,"tag":"eff_band17","count":2}),
        json!({"id":9,"round":1,"enemyId":"chest","row":10,"col":5,"coin":3}),
    ];
    let mut with = game();
    let piece = with.state.new_piece(PieceKind::Chess, "unit");
    with.players[0].hand[0] = Some(piece);
    with.players[0].command_marks = marks.to_vec();
    let mut without = with.clone();
    without.players[0].command_marks[0].as_object_mut().unwrap().remove("itemId");
    let frames = |g: &crate::match_state::Match| {
        vec![preparation(g)]
    };
    let drop = |frame: &mut Value| {
        let marks = frame.pointer_mut("/observation/commandMarks");
        for mark in marks.and_then(Value::as_array_mut).into_iter().flatten() {
            mark.as_object_mut().unwrap().remove("itemId");
        }
    };
    for solo in [false, true] {
        if solo {
            with.players.truncate(1);
            without.players.truncate(1);
        }
        let (mut now, before) = (frames(&with), frames(&without));
        assert_eq!(now[0]["observation"]["commandMarks"][0], json!({"tag":"eff_band24","itemId":"gear"}));
        now.iter_mut().for_each(drop);
        assert_eq!(now, before);
        assert_eq!(array(&now[0]["observation"]["commandMarks"]).len(), 3);
    }
}

#[test]
fn marks_and_tactics_expose_visible_effects_without_internal_ids() {
    let mut g = game();
    g.players[0].effects.push(json!({
        "iconKind":"team","data":{"effectId":"aid"},"name":"aid","params":{"secret":"internal"}
    }));
    g.players[0].command_marks = vec![
        json!({"round":0,"row":2,"col":3}),
        json!({"round":1,"healPlayerId":"private-1","heal":3,"secret":"internal"}),
    ];
    let frame = preparation(&g);
    let view = &frame["observation"];
    assert_eq!(view["activeTactics"][0]["id"], "aid");
    assert_eq!(view["commandMarks"], json!([{"healSeat":1,"heal":3}]));
    assert!(!view.to_string().contains("private-"));
    assert!(!view.to_string().contains("internal"));
}

#[test]
fn pick_order_uses_seats_and_hides_unavailable_cards() {
    let mut g = game();
    g.state.phase = Phase::SpDraft;
    g.state.sp = json!({"family":"supply","order":["private-1","private-0"],"idx":1,
        "picks":{"private-1":0},"taken":{"0":"private-1"},
        "cards":[{"idx":0,"kind":"tactic","id":"one"},{"idx":1,"kind":"tactic","id":"two","secret":"test"}]});
    assert!(view(&g, 1, DecisionKind::Card).is_err());
    let v = view(&g, 0, DecisionKind::Card).unwrap();
    assert_eq!(v["legal"], json!([["pickCard", 1]]));
    let choice = &v["observation"]["choice"];
    assert_eq!(choice["order"], json!([1, 0]));
    assert_eq!(choice["taken"], json!([0]));
    assert!(choice["cards"][1].get("secret").is_none());
    assert!(!v.to_string().contains("private-"));
}

fn draft_input(observation: &Value) -> Value {
    let mut input = observation.clone();
    let me = input["self"].as_object_mut().unwrap();
    for key in ["moves", "canArrange", "deployMap"] {
        me.shift_remove(key);
    }
    let level = me["shop"]["level"].clone();
    let source = me["shop"]["offer"]["source"].clone();
    me["shop"] = json!({"level":level,"source":source});
    input["nextEnemies"] = Value::Null;
    input
}

#[test]
fn a_card_page_masks_the_shop_in_the_observation() {
    let mut g = game();
    g.state.phase = Phase::SpDraft;
    g.state.sp = json!({"family":"supply","order":["private-0","private-1"],"idx":0,
        "picks":{},"taken":{},"cards":[{"idx":0,"kind":"tactic","id":"one"}]});
    g.players[0].shop.slots = vec![json!({"kind":"chess","id":"unit","basePrice":1})];
    g.players[0].shop.frozen = true;
    g.players[0].shop.free_refreshes = 2;
    g.players[0].shop.level = 3;
    for reward in [false, true] {
        if reward {
            g.players[0].offers.push(json!({"source":"merge","slots":[{"id":"unit","kind":"chess","price":0}]}));
        }
        let offer = reward.then(|| json!({"source":"merge","slots":null,"picks":null,"taken":null}));
        let v = view(&g, 0, DecisionKind::Card).unwrap();
        assert_eq!(v["legal"], json!([["pickCard", 0]]));
        let seen = &v["observation"];
        assert_eq!(
            seen["self"]["shop"],
            json!({"level":3,"slots":null,"offer":offer,"frozen":null,
                "refreshPrice":null,"freeRefreshes":null,"upgradePrice":null})
        );
        let mut whole = after_action(&g, 0).unwrap();
        assert_ne!(whole["self"]["shop"], seen["self"]["shop"]);
        whole["choice"] = seen["choice"].clone();
        assert_eq!(draft_input(&whole), draft_input(seen));
    }
    g.players[0].offers.clear();
    g.state.phase = Phase::Prep;
    let shop = &preparation(&g)["observation"]["self"]["shop"];
    assert_eq!(shop["slots"][0]["id"], "unit");
    assert_eq!(shop["frozen"], true);
}

#[test]
fn diy_only_enumerates_available_subsets_under_the_season_limit() {
    let mut g = game();
    g.state.phase = Phase::CustomCheck;
    let ps = &mut g.players[0];
    for id in ["a", "b", "c"] {
        Arc::make_mut(&mut ps.diy)
            .insert(id.into(), json!({"charId":id,"skillIndex":0}));
        Arc::make_mut(&mut ps.diy_records).insert(id.into(), json!({"diyFor":id}));
    }
    ps.diy_banned.push("c".into());
    let v = view(&g, 0, DecisionKind::DiyBring).unwrap();
    assert_eq!(
        v["legal"],
        json!([["pickDiy", []], ["pickDiy", ["a"]], ["pickDiy", ["b"]]])
    );
    let choice = &v["observation"]["choice"];
    assert_eq!(array(&choice["slots"]).len(), 2);
    assert_eq!(choice["slots"][0]["pick"]["charId"], "a");
    assert_eq!(choice["limits"]["1"], 1);
}

#[test]
fn simple_prices_preserve_rounding_and_defer_to_possible_hooks() {
    let mut g = game();
    let unit = json!({"kind":"chess","id":"unit","basePrice":2.5});
    let item = json!({"kind":"item","id":"first","basePrice":-1});
    for slot in [&unit, &item] {
        assert_eq!(g.simple_price(0, slot), Some(g.price_of(0, slot)));
    }
    g.players[0]
        .counters
        .insert("bondaddon:visi:disc".into(), json!(2));
    g.players[0]
        .command_discounts
        .push(json!({"remaining":1,"amount":1}));
    assert_eq!(g.simple_price(0, &unit), None);
    assert_eq!(g.simple_price(0, &item), None);
}

#[test]
fn purchases_use_displayed_price_and_original_slot() {
    let mut g = game();
    g.players[0].shop.slots = vec![
        Value::Null,
        json!({"kind":"chess","id":"unit","basePrice":3}),
        json!({"kind":"chess","id":"unit","basePrice":1,"sold":true}),
    ];
    g.players[0].funds = 2.;
    let before = (g.rng.shop.0, g.rng.meta.0);
    let v = preparation(&g);
    let slots = &v["observation"]["self"]["shop"]["slots"];
    assert_eq!(v["observation"]["self"]["canArrange"], true);
    assert!(slots[0].is_null());
    assert_eq!(slots[1]["price"], 3.);
    assert!(!array(&v["legal"]).iter().any(|a| a[0] == "buy"));
    assert_eq!(before, (g.rng.shop.0, g.rng.meta.0));
    g.players[0].funds = 3.;
    let v = preparation(&g);
    assert!(array(&v["legal"]).contains(&json!(["buy", 1])));
    g.step_preparation(0, &json!(["buy", 1])).unwrap();
    assert_eq!(g.players[0].funds, 0.);
    assert!(!array(&preparation(&g)["legal"]).contains(&json!(["buy", 1])));
}

#[test]
fn a_reward_closes_the_goods_and_a_personal_choice_everything() {
    let mut g = game();
    g.players[0].shop.slots = vec![json!({"kind":"chess","id":"unit","basePrice":1})];
    g.players[0].offers.push(json!({"source":"merge","slots":[
        {"id":"unit","kind":"chess","price":0},{"id":"unit","kind":"chess","sold":true}]}));
    g.players[0].funds = 99.;
    g.players[0].shop.upgrade_price = json!(4);
    assert_eq!(
        preparation(&g)["legal"],
        json!([["end"], ["pickReward", 0], ["levelUp"]])
    );
    let frame = preparation(&g);
    let shop = &frame["observation"]["self"]["shop"];
    assert_eq!(shop["slots"], json!([]));
    assert!(shop["refreshPrice"].is_null());
    assert_eq!(shop["upgradePrice"], 4.);
    assert!(shop["frozen"].is_null() && shop["freeRefreshes"].is_null());
    assert_eq!(shop["offer"]["slots"][0]["id"], "unit");
    assert_eq!(g.players[0].shop.slots.len(), 1);
    for slot in &mut g.players[0].hand {
        *slot = Some(g.state.new_piece(PieceKind::Chess, "unit"));
    }
    // A full bench: the pick waits until a piece is sold.
    for closed in [json!(["buy", 0]), json!(["refresh"]), json!(["freeze"])] {
        let refused = g.step_preparation(0, &closed).unwrap_err();
        assert_eq!(refused.1, Some("reward pending"));
    }
    let v = preparation(&g);
    assert_eq!(v["observation"]["self"]["canArrange"], true);
    let legal = array(&v["legal"]);
    assert!(!legal.iter().any(|a| a[0] == "pickReward"));
    let mut room = g.clone();
    let sell = legal.iter().find(|a| a[0] == "sell").unwrap();
    room.step_preparation(0, sell).unwrap();
    assert!(array(&preparation(&room)["legal"]).contains(&json!(["pickReward", 0])));
    room.step_preparation(0, &json!(["pickReward", 0])).unwrap();
}

#[test]
fn command_draft_cost_limit_and_random_outcome_are_distinct() {
    let mut g = game();
    g.players[0].band_id = Some("a".into());
    g.begin_command_prep(0);
    g.players[0]
        .command_drafts
        .push(json!({"id":"draft","cards":["bonus"]}));
    let prompt = preparation(&g);
    assert_eq!(prompt["observation"]["choice"]["kind"], "command");
    assert_eq!(prompt["legal"], json!([["pickCommand", "draft", 0]]));
    g.step_preparation(0, &prompt["legal"][0]).unwrap();
    let cmd = json!(["useCommand", "bonus", {}]);
    g.players[0].funds = 1.;
    assert!(!array(&preparation(&g)["legal"]).contains(&cmd));
    g.players[0].funds = 2.;
    let before = g.rng.meta.0;
    let v = preparation(&g);
    assert!(array(&v["legal"]).contains(&cmd));
    assert_eq!(g.rng.meta.0, before);
    let mut g2 = g.clone();
    g2.rng.meta.draw();
    assert_eq!(preparation(&g2), v);
    g.step_preparation(0, &cmd).unwrap();
    assert_eq!(g.rng.meta.0, g2.rng.meta.0, "only submission uses the draw");
    assert!((3.0..=5.0).contains(&g.players[0].funds));
    assert!(!array(&preparation(&g)["legal"]).contains(&cmd));
}

#[test]
fn overflow_prompts_without_exposing_contents_or_unlocking_hidden_items() {
    use crate::player::common::TEMP_SIZE;
    let mut g = game();
    for i in 0..TEMP_SIZE {
        let p = g.state.new_piece(PieceKind::Item, "first");
        g.players[0].put_temp(i, p, true);
    }
    let full = preparation(&g);
    assert_eq!(full["observation"]["self"]["overflowWarning"], false);
    let hidden = g.state.new_piece(PieceKind::Item, "second");
    let uid = hidden.uid;
    g.players[0].put_temp(TEMP_SIZE, hidden, true);
    let warning = preparation(&g);
    assert_eq!(warning["observation"]["self"]["overflowWarning"], true);
    assert_eq!(warning["legal"], full["legal"]);
    assert!(array(&warning["legal"]).contains(&json!(["end"])));
    assert_eq!(
        warning["observation"]["self"]["temp"],
        full["observation"]["self"]["temp"]
    );
    assert!(!warning.to_string().contains("second"));

    let host = g.state.new_piece(PieceKind::Chess, "unit");
    let host_uid = host.uid;
    let mut direct = g.clone();
    direct.players[0].hand[0] = Some(host);
    let shown = preparation(&direct);
    for action in [
        json!(["destroy", uid]),
        json!(["equip", uid, host_uid]),
        json!(["move", uid, {"area":"temp","idx":0}]),
    ] {
        assert!(direct.step_preparation(0, &action).is_err(), "{action}");
        assert!(direct.players[0].find(uid).is_some(), "{action}");
        assert_eq!(preparation(&direct), shown, "{action}");
    }

    // A different quantity or a different item in the hidden queue must
    // yield exactly the same view, including the set of possible actions.
    let mut more = g.clone();
    let extra = more.state.new_piece(PieceKind::Item, "first");
    more.players[0].put_temp(TEMP_SIZE + 1, extra, true);
    assert_eq!(warning, preparation(&more));

    let mut deferred = g.clone();
    let next_prep = deferred.players[0].preps_ended + 1;
    deferred.players[0].set_temp_due(uid, next_prep);
    assert_eq!(preparation(&deferred), full);
    deferred.end_player_prep(0);
    assert!(deferred.players[0].find(uid).is_some());

    let mut ending = g.clone();
    ending.step_preparation(0, &json!(["end"])).unwrap();
    assert!(ending.players[0].find(uid).is_some());
    ending.end_player_prep(0);
    assert!(ending.players[0].find(uid).is_none());

    // Freeing a slot saves the queued item and makes it actionable.
    let first = &full["observation"]["self"]["temp"][0]["uid"];
    g.step_preparation(0, &json!(["destroy", first])).unwrap();
    let saved = preparation(&g);
    assert_eq!(saved["observation"]["self"]["overflowWarning"], false);
    assert_eq!(saved["observation"]["self"]["temp"][0]["uid"], uid);
    assert!(array(&saved["legal"]).contains(&json!(["destroy", uid])));
}

#[test]
fn observed_layout_inputs_agree_with_the_move_planner() {
    let mut g = game();
    let p = g.state.new_piece(PieceKind::Chess, "unit");
    g.players[0].hand[0] = Some(p);
    g.players[0].command_marks.push(json!({
        "round":1,"enemyId":"enemy_9038_achest","row":11,"col":5
    }));
    let v = preparation(&g);
    let me = &v["observation"]["self"];
    assert_eq!(me["hand"][0]["tileTypes"], json!(["melee"]));
    let uid = &me["hand"][0]["uid"];
    let dir = &me["directions"][0];
    let goal = |row| json!({"pieces":[{"uid":uid,"row":row,"col":5,"dir":dir}],"summons":[]});
    let shown = |row| {
        array(&me["deployMap"])
            .iter()
            .any(|t| t["row"] == row && t["col"] == 5)
    };
    assert!(!shown(11));
    assert!(g.plan_layout(0, &goal(11)).is_err());
    assert!(shown(10));
    let moves = g.plan_layout(0, &goal(10)).unwrap();
    assert_eq!(v, preparation(&g));
    g.play_moves(0, &moves).unwrap();
    let board = &preparation(&g)["observation"]["self"]["board"];
    assert_eq!(&board[0]["uid"], uid);
    assert_eq!(board[0]["row"], 10);
    assert_eq!(&board[0]["dir"], dir);
}

#[test]
fn replacement_is_an_explicit_choice_and_board_identity_is_stable() {
    let mut g = game();
    let mut p = g.state.new_piece(PieceKind::Chess, "unit");
    let old = g.state.new_piece(PieceKind::Item, "first");
    let new = g.state.new_piece(PieceKind::Item, "second");
    let expected = json!(["equip", new.uid, p.uid, old.uid]);
    p.items = Some(vec![old]);
    p.dir = Some("LEFT".into());
    g.players[0].board.push(("10,5".into(), p));
    g.players[0].temp[0] = Some(new);
    let v = preparation(&g);
    let piece = &v["observation"]["self"]["board"][0];
    assert_eq!(piece["uid"], expected[2]);
    assert_eq!(piece["items"][0]["uid"], expected[3]);
    assert_eq!(
        (piece["row"].as_i64(), piece["col"].as_i64()),
        (Some(10), Some(5))
    );
    assert_eq!(piece["dir"], "LEFT");
    let equips = array(&v["legal"])
        .iter()
        .filter(|a| a[0] == "equip")
        .collect::<Vec<_>>();
    assert_eq!(equips, vec![&expected]);
    g.step_preparation(0, &expected).unwrap();
    assert_eq!(
        preparation(&g)["observation"]["self"]["board"][0]["items"][0]["uid"],
        expected[1]
    );
}

// Covers the opening and preparation options of the real season. Ignored without the season data,
// so that it never passes without checking anything.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn actual_season_each_listed_action_is_accepted_at_its_boundary() {
    let dir = std::env::var_os("SIMCORE_DATA").expect("set SIMCORE_DATA to the season data");
    let season = Season::open(Path::new(&dir)).unwrap();
    for (mode, n) in [("mode_single_20", 1), ("mode_multi_normal", 4)] {
        let gd = season.modes.get(mode).unwrap();
        for (id, item) in crate::entries(&gd.raw()["items"]) {
            assert_eq!(item["itemType"], "EQUIP", "no action uses {id}");
            assert_ne!(
                super::prep::equip_effect(item),
                "unknown",
                "missing item observation for {id}"
            );
        }
        for seed in 0..10 {
            let mut f = Flow::new(Match::new(gd.clone(), MatchOptions { seed }, seats(n)).unwrap())
                .unwrap();
            let mut ended = 0;
            let mut bought = vec![false; n];
            while let Boundary::Decision(d) = f.advance().unwrap() {
                let v = view(&f.game, d.seat, d.kind).unwrap();
                let actions = array(&v["legal"]);
                for action in actions {
                    f.clone()
                        .step(d.id, action)
                        .unwrap_or_else(|e| panic!("{mode} {seed} {d:?} {action}: {e}"));
                }
                let selected = if d.kind == DecisionKind::Prep {
                    let buy = actions.iter().find(|a| a[0] == "buy" && !bought[d.seat]);
                    if let Some(buy) = buy {
                        bought[d.seat] = true;
                        buy
                    } else if let Some(end) = actions.iter().find(|a| a[0] == "end") {
                        ended += 1;
                        end
                    } else {
                        &actions[0]
                    }
                } else {
                    &actions[seed as usize % actions.len()]
                };
                f.step(d.id, selected).unwrap();
            }
            assert_eq!(ended, n);
            assert!(bought.iter().any(|&b| b));
        }
    }
}

#[test]
fn no_guessing_an_overflow_piece_or_equip_uid_for_a_board_edit() {
    use crate::player::common::TEMP_SIZE;
    let mut g = game();
    let unit = g.state.new_piece(PieceKind::Chess, "unit");
    let hidden = unit.uid;
    g.players[0].put_temp(TEMP_SIZE, unit, true);
    let item = g.state.new_piece(PieceKind::Item, "first");
    let gear = item.uid;
    g.players[0].put_temp(0, item, true);
    assert_eq!(preparation(&g)["observation"]["self"]["moves"], json!([]));
    for uid in [hidden, gear] {
        assert!(
            g.plan_move(0, &json!(["deploy", uid, 10, 4, "RIGHT"]))
                .is_err()
        );
        assert!(g.plan_moves_to(0, &[(uid, (10, 4), "RIGHT")], &[]).is_err());
    }
}

#[test]
fn preparation_preserves_board_order_and_current_piece_identity() {
    let gd = Arc::new(GameData::new(
        Arc::new(game().gd.raw().clone()),
        "mode_single_20",
    ));
    let mut g = Match::new(gd, MatchOptions::default(), seats(1)).unwrap();
    g.state.phase = Phase::Prep;
    g.state.round = 1;
    for at in ["9,5", "10,4", "9,4"] {
        let p = g.state.new_piece(PieceKind::Chess, "unit");
        g.players[0].board.push((at.into(), p));
    }
    for order in [[1, 2, 0], [0, 2, 1]] {
        let full = preparation(&g);
        let expected = order.map(|i| g.players[0].board[i].1.uid);
        let sells: Vec<_> = array(&full["legal"])
            .iter()
            .filter(|a| a[0] == "sell")
            .map(|a| a[1].as_u64().unwrap())
            .collect();
        assert_eq!(sells, expected);
        let me = &full["observation"]["self"];
        for (i, uid) in expected.into_iter().enumerate() {
            assert_eq!(me["board"][i]["uid"], uid);
            assert_eq!(me["moves"][i]["uid"], uid);
        }
        let board = &mut g.players[0].board;
        (board[0].0, board[1].0) = (board[1].0.clone(), board[0].0.clone());
    }
}

#[test]
fn compact_masks_agree_with_actual_execution_including_a_blocked_tile() {
    check_compact_masks(2); // Full board. A swap is still legal.
    check_compact_masks(3);
}

fn check_compact_masks(cap: i32) {
    use crate::player::movement::DIRECTIONS;
    let mut g = game();
    g.players[0].deploy_cap_bonus = cap - g.gd.deploy_cap();
    g.players[0].tile_overrides = json!({"10,7": "ranged"});
    for col in [4, 5] {
        let p = g.state.new_piece(PieceKind::Chess, "unit");
        g.players[0].board.push((format!("10,{col}"), p));
    }
    g.players[0].hand[0] = Some(g.state.new_piece(PieceKind::Chess, "unit"));
    g.players[0]
        .command_marks
        .push(json!({"enemyId":"enemy_9038_achest","round":1,"row":10,"col":6}));
    let frame = preparation(&g);
    let me = &frame["observation"]["self"];
    let cells = array(&me["deployMap"]);
    assert!(!cells.is_empty());
    assert!(!cells.iter().any(|c| c["row"] == 10 && c["col"] == 6));
    let moves = array(&me["moves"]);
    assert_eq!(moves.len(), 3);
    for actor in moves {
        let uid = &actor["uid"];
        let source = array(&me["board"]).iter().find(|p| p["uid"] == *uid);
        assert!(
            g.plan_move(0, &json!(["move", uid, 10, 6, "LEFT"]))
                .is_err()
        );
        let withdraw = g.plan_move(0, &json!(["withdraw", uid]));
        assert_eq!(actor["withdraw"], withdraw.is_ok());
        if let Ok(step) = withdraw {
            g.clone().play_moves(0, &[step]).unwrap();
        }
        for (i, cell) in cells.iter().enumerate() {
            let (r, c) = (&cell["row"], &cell["col"]);
            if *r == 10 && *c == 7 {
                assert_eq!(actor["mask"][i], 0); // Melee pieces on a ranged tile.
            }
            if source.is_none() && *r == 10 && (*c == 4 || *c == 8) {
                let can_deploy = *c == 4 || cap > 2;
                assert_eq!(actor["mask"][i], if can_deploy { 15 } else { 0 });
            }
            let kind = match source {
                None => "deploy",
                Some(p) if p["row"] == *r && p["col"] == *c => "turn",
                _ => "move",
            };
            for (bit, dir) in DIRECTIONS.iter().enumerate() {
                let allowed = actor["mask"][i].as_u64().unwrap() & (1 << bit) != 0;
                let step = g.plan_move(0, &json!([kind, uid, r, c, dir]));
                assert_eq!(allowed, step.is_ok());
                let raw = json!(["move",uid,{"area":"board","row":r,"col":c},dir]);
                let noop = kind == "turn" && source.unwrap()["dir"] == *dir;
                assert_eq!(
                    allowed,
                    !noop && g.clone().step_preparation(0, &raw).is_ok()
                );
            }
        }
    }
}
