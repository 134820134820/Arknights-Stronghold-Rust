use super::*;
use std::{path::Path, sync::OnceLock};

fn season() -> &'static Season {
    static SEASON: OnceLock<Season> = OnceLock::new();
    SEASON.get_or_init(|| {
        let path =
            std::env::var_os("SIMCORE_DATA").expect("set SIMCORE_DATA to the season release");
        Season::open(Path::new(&path)).unwrap()
    })
}

fn prep() -> Value {
    json!({"op":"live_view","game_id":"test","mode":"mode_single_20","seats":1,"seat":0,
    "view":{"round":1,"map":"act3autochess_m02","self":{
        "strategy":null,"lp":10,"funds":4,"board":[],"temp":[],
        "hand":[{"uid":1,"kind":"chess","id":"chess_char_1_01_a","items":[]}],
        "shop":{"level":1,"upgradePrice":4,"frozen":false,"freeRefreshes":0,"refreshPrice":1,
            "slots":[{"kind":"chess","id":"chess_char_1_02_a","price":2}],"offer":null}
    }}})
}

fn plan(id: &Value) -> Value {
    json!({"op":"live_plan","game_id":"test","decision_id":id,"seat":0,
        "layout":{"pieces":[{"uid":1,"row":9,"col":3,"dir":"RIGHT"}],"summons":[]}})
}

#[test]
fn allies_only_include_visible_summaries() {
    let ally = json!({"seat":1,"lp":5,"hand":[{}],"funds":9,"private":true});
    let filtered = visible_allies(&json!([ally]), 0, 2).unwrap();
    assert_eq!(filtered[0]["lp"], 5);
    for key in ["hand", "funds", "private"] {
        assert!(filtered[0].get(key).is_none());
    }
    assert!(visible_allies(&json!([ally, ally]), 0, 2).is_err());
    assert!(visible_allies(&json!([ally]), 1, 2).is_err());
}

#[test]
fn rejects_unknown_switches() {
    let mut req = prep();
    req["auto"] = json!(true);
    assert!(Request::deserialize(&req).is_err());
    let mut req = plan(&json!(1));
    req["seat"] = Value::Null;
    assert!(Request::deserialize(&req).is_err());
}

#[test]
fn an_untracked_income_cannot_be_filled_by_the_view() {
    let frame = json!({"legal":[], "observation":{"self":{"shop":{}, "itemIncome":0,
        "bonds":[{"bondId":"a","layers":0},{"bondId":"b","layers":0}]}}});
    let mut missing = frame.clone();
    seat::visible_actions(&mut missing, &json!({"shop":{}}), false);
    let me = &missing["observation"]["self"];
    assert!(me["itemIncome"].is_null());
    assert!(me["bonds"][0]["layers"].is_null());
    let mut shown = frame;
    seat::visible_actions(
        &mut shown,
        &json!({"shop":{}, "itemIncome":0, "bonds":[{"bondId":"b","layers":0}]}),
        false,
    );
    let me = &shown["observation"]["self"];
    assert!(me["itemIncome"].is_null());
    assert!(me["bonds"][0]["layers"].is_null());
    assert_eq!(me["bonds"][1]["layers"], 0);
}

#[test]
fn unknown_controls_are_not_free_actions() {
    let mut f = json!({"legal":[["freeze"],["levelUp"],["refresh"],["end"]],"observation":{"self":{"shop":{"refreshPrice":1,"freeRefreshes":0,"upgradePrice":0,"frozen":false}}}});
    seat::visible_actions(&mut f, &json!({"funds":4,"shop":{}}), false);
    assert_eq!(f["legal"], json!([["end"]]));
    let mut hide =
        json!({"legal":[["refresh"]],"observation":{"self":{"shop":{"refreshPrice":1}}}});
    seat::visible_actions(
        &mut hide,
        &json!({"funds":4,"shop":{"freeRefreshes":0}}),
        false,
    );
    assert!(hide["observation"]["self"]["shop"]["refreshPrice"].is_null());
    assert_eq!(hide["legal"], json!([]));
    assert_eq!(
        f["observation"]["self"]["shop"],
        json!({"refreshPrice":null,"freeRefreshes":null,"upgradePrice":null,"frozen":null})
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn plan_is_preview_only_and_each_read_invalidates_the_last() {
    let mut live = Live::default();
    let req = prep();
    let first = live.request(season(), &req).unwrap();
    assert!(
        first["legal"]
            .as_array()
            .unwrap()
            .contains(&json!(["buy", 0]))
    );
    assert!(first["observation"]["nextEnemies"].is_null());
    let drag = plan(&first["decision_id"]);
    let expected = json!({"steps":[{"op":"deploy","uid":1,"row":9,"col":3,"dir":"RIGHT"}]});
    assert_eq!(live.request(season(), &drag).unwrap(), expected);
    assert_eq!(live.request(season(), &drag).unwrap(), expected);
    let next = live.request(season(), &req).unwrap();
    assert_eq!(next["observation"], first["observation"]);
    assert!(live.request(season(), &drag).is_err());
    let mut wrong = plan(&next["decision_id"]);
    wrong["game_id"] = "other".into();
    assert!(live.request(season(), &wrong).is_err());
    let mut unreadable = req.clone();
    unreadable["view"]["map"] = "unknown".into();
    assert!(live.request(season(), &unreadable).is_err());
    assert!(live.request(season(), &plan(&next["decision_id"])).is_err());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn equipment_consumption_and_move_are_read_back_together() {
    let mut req = prep();
    let mut live = Live::default();
    req["view"]["self"]["hand"][0]["items"] = json!([{"id":"chess_item_1_01_e_a","uid":9}]);
    let first = live.request(season(), &req).unwrap();
    assert_eq!(
        first["observation"]["self"]["hand"][0]["items"][0]["uid"],
        9
    );
    let me = &mut req["view"]["self"];
    let mut deployed = me["hand"][0].take();
    deployed["row"] = 9.into();
    deployed["col"] = 3.into();
    deployed["dir"] = "RIGHT".into();
    deployed["items"] = Value::Null;
    me["board"] = json!([deployed]);
    req["verified"] = json!(["/self/board", "/self/hand"]);
    assert!(live.request(season(), &req).is_err());
    req["view"]["self"]["board"][0]["items"] = json!([]);
    let next = live.request(season(), &req).unwrap();
    let ps = &next["observation"]["self"];
    assert_eq!(ps["board"][0]["uid"], 1);
    assert_eq!(ps["board"][0]["items"], json!([]));
    assert!(ps["hand"][0].is_null());
    assert_eq!(
        live.request(season(), &plan(&next["decision_id"])).unwrap()["steps"],
        json!([])
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reward_overlay_and_observed_prices_override_the_shop() {
    let mut req = prep();
    let mut live = Live::default();
    req["view"]["self"]["shop"]["slots"][0]["price"] = 5.into();
    req["view"]["self"]["shop"]["slots"][0]["standIn"] = json!("guest");
    let read = live.request(season(), &req).unwrap();
    let card = &read["observation"]["self"]["shop"]["slots"][0];
    assert_eq!(card["standIn"], "guest");
    assert_eq!(card["id"], "chess_char_1_02_a");
    assert!(
        !read["legal"]
            .as_array()
            .unwrap()
            .contains(&json!(["buy", 0]))
    );
    req["verified"] = json!(["/self/shop/offer"]);
    req["view"]["self"]["shop"] = json!({"level":1,"slots":[],"offer":{
        "slots":[{"kind":"chess","id":"chess_char_1_03_a","price":0}]},
        "frozen":null,"freeRefreshes":null,"upgradePrice":null,"refreshPrice":null});
    let read = live.request(season(), &req).unwrap();
    let options = read["legal"].as_array().unwrap();
    assert!(options.contains(&json!(["pickReward", 0])));
    // The reward takes the goods' place; everything else on the board stays open.
    assert!(
        !options
            .iter()
            .any(|a| ["buy", "freeze", "refresh", "levelUp"].contains(&a[0].as_str().unwrap()))
    );
    assert!(live.request(season(), &plan(&read["decision_id"])).is_ok());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn goods_named_under_a_reward_stay_out_of_the_observation() {
    let mut req = prep();
    let mut live = Live::default();
    let shop = &mut req["view"]["self"]["shop"];
    shop["slots"][0]["standIn"] = json!("guest");
    shop["offer"] = json!({"slots":[{"kind":"chess","id":"chess_char_1_03_a","price":0,"standIn":"other"}]});
    let read = live.request(season(), &req).unwrap();
    let shop = &read["observation"]["self"]["shop"];
    assert_eq!(shop["slots"], json!([]));
    assert_eq!(shop["offer"]["slots"][0]["standIn"], "other");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_malformed_view_is_refused_and_leaves_the_ledger() {
    let mut live = Live::default();
    let req = prep();
    live.request(season(), &req).unwrap();
    let export = json!({"op":"live_export","game_id":"test"});
    let saved = live.request(season(), &export).unwrap();
    for me in [json!([]), json!(false), json!(0), json!("")] {
        let mut bad = req.clone();
        bad["view"]["self"] = me;
        assert!(live.request(season(), &bad).is_err(), "{bad}");
        assert_eq!(live.request(season(), &export).unwrap(), saved);
        assert!(Live::default().request(season(), &bad).is_err(), "{bad}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn refuses_unknown_inventory_duplicates_and_wrong_seats() {
    for key in ["hand", "board", "temp", "funds", "lp", "shop"] {
        let mut req = prep();
        req["view"]["self"][key] = Value::Null;
        assert!(Live::default().request(season(), &req).is_err(), "{key}");
    }
    let mut req = prep();
    req["view"]["self"]["seat"] = 1.into();
    assert!(Live::default().request(season(), &req).is_err());
    let mut req = prep();
    req["view"]["self"]["temp"] = json!([{"uid":1,"id":"chess_item_1_01_e_a","kind":"item"}]);
    assert!(
        Live::default()
            .request(season(), &req)
            .unwrap_err()
            .contains("duplicate")
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn summon_identity_is_local_to_the_current_reading_and_game() {
    let mut live = Live::default();
    let mut req = prep();
    let me = &mut req["view"]["self"];
    me["slotsLeft"] = 1.into();
    me["board"] = json!([
        {"row":10,"col":4,"kind":"chess","id":"chess_char_3_14_a","dir":"RIGHT","uid":2,"items":[]},
        {"row":11,"col":4,"kind":"chess","id":"chess_char_3_14_a","dir":"RIGHT","uid":3,"items":[]},
        {"row":10,"col":6,"kind":"token","id":"token_10028_vigil_wolf","uid":4,"dir":"RIGHT","owner":3}
    ]);
    live.request(season(), &req).unwrap();
    req["view"]["self"]["board"][2]["owner"] = Value::Null;
    let r = live.request(season(), &req).unwrap();
    let wolf = r["observation"]["self"]["board"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["uid"] == 4)
        .unwrap();
    assert_eq!(wolf["owner"], 3);
    assert_eq!(r["observation"]["self"]["deployCap"], 3);
    req["game_id"] = "next-game".into();
    let owner = |live: &mut Live, req: &Value| {
        let r = live.request(season(), req).unwrap();
        let board = r["observation"]["self"]["board"].as_array().unwrap();
        let wolves = board.iter().filter(|p| p["kind"] == "token");
        wolves
            .map(|p| (p["uid"].as_u64().unwrap(), p["owner"].as_u64().unwrap()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let mut twins = req.clone();
    twins["view"]["self"]["board"] = json!([
        {"row":9,"col":3,"kind":"chess","id":"chess_char_3_14_a","dir":"LEFT","uid":2,"items":[]},
        {"row":11,"col":4,"kind":"chess","id":"chess_char_3_14_a","dir":"RIGHT","uid":3,"items":[]},
        {"row":11,"col":5,"kind":"token","id":"token_10028_vigil_wolf","uid":4,"dir":"RIGHT"}
    ]);
    assert_eq!(owner(&mut Live::default(), &twins)[&4], 3);
    twins["view"]["self"]["board"][0]["uid"] = 3.into();
    twins["view"]["self"]["board"][1]["uid"] = 2.into();
    assert_eq!(owner(&mut Live::default(), &twins)[&4], 2);
    // A wolf only one twin reaches is settled before the one that both reach.
    twins["view"]["self"]["board"] = json!([
        {"row":11,"col":4,"kind":"chess","id":"chess_char_3_14_a","dir":"RIGHT","uid":3,"items":[]},
        {"row":11,"col":5,"kind":"chess","id":"chess_char_3_14_a","dir":"RIGHT","uid":2,"items":[]},
        {"row":11,"col":7,"kind":"token","id":"token_10028_vigil_wolf","uid":4,"dir":"RIGHT"},
        {"row":11,"col":8,"kind":"token","id":"token_10028_vigil_wolf","uid":5,"dir":"RIGHT"}
    ]);
    let both = owner(&mut Live::default(), &twins);
    assert_eq!((both[&4], both[&5]), (3, 2));
    owner(&mut live, &req);
    req["view"]["self"]["board"][2]["uid"] = 5.into();
    req["view"]["self"]["board"][2]["owner"] = Value::Null;
    req["view"]["self"]["deployCap"] = 4.into();
    assert!(
        live.request(season(), &req)
            .unwrap_err()
            .contains("slotsLeft")
    );
    req["view"]["self"]["deployCap"] = 3.into();
    req["view"]["self"]["board"][2]["owner"] = 3.into();
    req["verified"] = json!(["/self/hand"]);
    req["view"]["self"]["hand"] =
        json!([{"uid":6,"id":"token_10028_vigil_wolf","kind":"token","count":99,"owner":3}]);
    assert!(
        live.request(season(), &req)
            .unwrap_err()
            .contains("more summons")
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn visible_opening_and_draft_keep_exact_seats_and_choices() {
    let mut req = prep();
    let mut live = Live::default();
    let groups = json!([
        [
            "yanShip",
            "sargonShip",
            "victoriaShip",
            "kjeragShip",
            "egirShip"
        ],
        [
            "siracusaShip",
            "kazimierzShip",
            "ursusShip",
            "iberiaShip",
            "lethaniaShip"
        ]
    ]);
    req["view"] = json!({"round":0,"choice":{"kind":"bond","groups":groups}});
    let r = live.request(season(), &req).unwrap();
    assert_eq!(
        r["legal"],
        json!([["pickBondGroup", 0], ["pickBondGroup", 1]])
    );
    assert_eq!(r["observation"]["choice"]["groups"], groups);
    req["view"]["choice"] = json!({"kind":"info"});
    assert_eq!(
        live.request(season(), &req).unwrap()["legal"],
        json!([["infoReady"]])
    );
    req["view"]["choice"] = json!({"kind":"diy","slots":[]});
    assert_eq!(
        live.request(season(), &req).unwrap()["legal"],
        json!([["pickDiy", []]])
    );
    req["mode"] = "mode_multi_normal".into();
    req["seats"] = 2.into();
    req["seat"] = 1.into();
    req["game_id"] = json!("multi");
    let gd = season().modes.get("mode_multi_normal").unwrap();
    let taken = gd.band_ids()[0];
    req["view"]["choice"] = json!({"kind":"band","idx":1,"order":[0,1],"skipsLeft":0,"picks":[{"seat":0,"strategy":taken}]});
    let r = live.request(season(), &req).unwrap();
    assert!(
        !r["legal"]
            .as_array()
            .unwrap()
            .contains(&json!(["pickBand", taken]))
    );
    let other = gd.band_ids()[1];
    let picks = json!([{"seat":0,"strategy":taken},{"seat":2,"strategy":other}]);
    req["seats"] = 4.into();
    req["game_id"] = json!("rejoined");
    for (order, picks, fits) in [
        (json!([null, null, 1, 3]), picks.clone(), true),
        (json!([null, 2, 1]), picks.clone(), true),
        (json!([null, 3, 1]), picks.clone(), false),
        (json!([null, null, 1, 2]), picks.clone(), false),
        (json!([null, null, 1, null]), picks.clone(), false),
        (json!([null, null, 1]), json!([picks[0]]), false),
        (json!([null, null, null]), picks.clone(), false),
    ] {
        req["view"]["choice"] =
            json!({"kind":"band","idx":2,"order":order,"skipsLeft":0,"picks":picks});
        let r = live.request(season(), &req);
        assert_eq!(r.is_ok(), fits, "{order}");
        if let Ok(r) = r {
            assert_eq!(r["observation"]["choice"]["order"], order);
            for id in [taken, other] {
                assert!(
                    !r["legal"]
                        .as_array()
                        .unwrap()
                        .contains(&json!(["pickBand", id]))
                );
            }
        }
    }
    req["seats"] = 2.into();
    req["game_id"] = json!("separate card reading");
    req["view"] = json!({"round":3,"map":"act3autochess_m02","choice":{
        "kind":"card","order":[0,1],"idx":1,"family":"item","taken":[1],
        "cards":[{"kind":"item","id":"chess_item_1_01_e_a"},{"kind":"item","id":"chess_item_1_02_e_a"}]}});
    assert_eq!(
        live.request(season(), &req).unwrap()["legal"],
        json!([["pickCard", 0]])
    );
    req["view"]["choice"]["order"] = json!([null, 1]);
    assert_eq!(
        live.request(season(), &req).unwrap()["legal"],
        json!([["pickCard", 0]])
    );
    req["view"]["choice"]["taken"] = json!([]);
    assert!(live.request(season(), &req).is_err());
    req["view"]["choice"]["taken"] = json!([1]);
    req["view"]["choice"]["cards"][0]["id"] = "unknown".into();
    assert!(live.request(season(), &req).is_err());
    req["view"]["choice"]["cards"][0]["id"] = "chess_item_1_01_e_a".into();
    req["view"]["choice"]["idx"] = 0.into();
    assert!(live.request(season(), &req).is_err());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn simulated_prompts_reopen_as_live_without_a_hidden_match() {
    use simcore_match::flow::phases::{Boundary, Flow};
    use std::collections::BTreeSet;
    let gd = season().modes.get("mode_single_20").unwrap();
    let modes = gd.config()["modes"].as_object().unwrap();
    let modes: Vec<_> = modes
        .iter()
        .filter_map(|(id, row)| match row["type"].as_str()? {
            "SINGLE" => Some((id.as_str(), 1)),
            "MULTI" => Some((id.as_str(), 4)),
            _ => None,
        })
        .collect();
    for level in 1..=20 {
        assert!(modes.contains(&(format!("mode_single_{level}").as_str(), 1)));
    }
    assert!(modes.iter().any(|(_, seats)| *seats == 4));
    for ((mode, seats), seed) in modes
        .into_iter()
        .flat_map(|mode| (1..=5).map(move |seed| (mode, seed)))
    {
        let players = (0..seats)
            .map(|seat| Seat::from_account(seat, &json!({})).unwrap())
            .collect();
        let gd = season().modes.get(mode).unwrap();
        let game = Match::new(gd, MatchOptions { seed }, players).unwrap();
        let mut flow = Flow::new(game).unwrap();
        let mut reached = BTreeSet::new();
        loop {
            let d = match flow.advance().unwrap() {
                Boundary::Decision(d) => d,
                Boundary::Battle(_) => break,
                Boundary::Result(_) => panic!("match ended before its first combat"),
            };
            let source = decision::view(&flow.game, d.seat, d.kind).unwrap();
            let req = json!({"op":"live_view","game_id":"check","seat":d.seat,"seats":seats,"mode":mode,"view":source["observation"]});
            let screen = Live::default()
                .request(season(), &req)
                .unwrap_or_else(|e| panic!("{mode} seed {seed} {:?}: {e}", d.kind));
            assert_eq!(
                screen["legal"], source["legal"],
                "{mode} seed {seed} {:?}",
                d.kind
            );
            assert_eq!(
                screen["observation"]["choice"], source["observation"]["choice"],
                "{mode} seed {seed} {:?}",
                d.kind
            );
            if d.kind == DecisionKind::Prep {
                for key in source["observation"]["self"].as_object().unwrap().keys() {
                    if matches!(
                        key.as_str(),
                        "itemIncome" | "pendingFunds" | "roundGained" | "perfectStreak"
                    ) {
                        assert!(screen["observation"]["self"][key].is_null());
                        continue;
                    }
                    assert_eq!(
                        screen["observation"]["self"][key], source["observation"]["self"][key],
                        "{key}, {mode} seed {seed}"
                    );
                }
                reached.insert(d.seat);
            }
            let legal = source["legal"].as_array().unwrap();
            let action = legal.iter().find(|a| a[0] == "end").unwrap_or(&legal[0]);
            flow.step(d.id, action).unwrap();
        }
        assert_eq!(reached.len(), seats);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn unit_marks_take_the_effect_of_the_command_in_view() {
    use simcore_match::flow::phases::{Boundary, Flow};
    let gd = season().modes.get("mode_single_20").unwrap();
    let seat = Seat::from_account(0, &json!({})).unwrap();
    let mut flow =
        Flow::new(Match::new(gd, MatchOptions { seed: 9 }, vec![seat]).unwrap()).unwrap();
    let mut view = loop {
        let Boundary::Decision(d) = flow.advance().unwrap() else {
            panic!("missing prep")
        };
        let frame = decision::view(&flow.game, d.seat, d.kind).unwrap();
        if d.kind == DecisionKind::Prep {
            break frame["observation"].clone();
        }
        flow.step(d.id, &frame["legal"][0]).unwrap();
    };
    let marks = |v: &Value| {
        let mut live = Live::default();
        let req = json!({"op":"live_view","game_id":"marks","mode":"mode_single_20","seats":1,"seat":0,"view":v});
        live.request(season(), &req).unwrap();
        live.current.unwrap().game.players[0].command_marks.clone()
    };
    view["self"]["strategy"] = json!("band_limit");
    view["self"]["command"] = json!({"effectId":"aceffect_band_87","currentCost":0});
    view["commandMarks"] = json!([]);
    assert!(marks(&view).is_empty());
    view["commandMarks"] = json!([{"uid":7}]);
    let seen = marks(&view);
    assert_eq!(seen[0]["uid"], 7);
    assert_eq!(seen[0]["layerCapBonus"], view["round"]);
    assert!(view["commandMarks"][0]["layerCapBonus"].is_null());

    view["commandMarks"] = json!([{"uid":7,"layerCapBonus":999}]);
    assert_eq!(marks(&view)[0]["layerCapBonus"], view["round"]);

    view["self"]["strategy"] = json!("band_prepfin");
    view["self"]["command"] = json!({"effectId":"aceffect_band_90","currentCost":0});
    view["commandMarks"] = json!([{"uid":7,"count":1}]);
    assert_eq!(marks(&view)[0]["event"], "SERVER_PREP_FIN");
    view["commandMarks"] = json!([{"uid":7,"count":2}]);
    assert!(marks(&view)[0]["event"].is_null());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn observed_terrain_applies_to_both_view_and_layout() {
    let mut req = prep();
    let mut live = Live::default();
    let first = live.request(season(), &req).unwrap();
    let mut terrain = first["observation"]["self"]["deployMap"].clone();
    terrain
        .as_array_mut()
        .unwrap()
        .retain(|t| !(t["row"] == 9 && t["col"] == 3));
    req["view"]["self"]["deployMap"] = terrain.clone();
    let blocked = live.request(season(), &req).unwrap();
    assert_eq!(blocked["observation"]["self"]["deployMap"], terrain);
    assert!(
        live.request(season(), &plan(&blocked["decision_id"]))
            .is_err()
    );
    req["view"]["self"]["deployMap"] = Value::Null;
    req["view"]["commandMarks"] = json!([{"enemyId":"enemy_9038_achest","row":9,"col":3}]);
    let chest = live.request(season(), &req).unwrap();
    assert_eq!(chest["observation"]["self"]["deployMap"], terrain);
    assert!(
        live.request(season(), &plan(&chest["decision_id"]))
            .is_err()
    );
    req["view"]["commandMarks"] = Value::Null;
    req["view"]["self"]["canArrange"] = false.into();
    let closed = live.request(season(), &req).unwrap();
    assert_eq!(closed["observation"]["self"]["canArrange"], false);
    assert!(
        live.request(season(), &plan(&closed["decision_id"]))
            .is_err()
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn personal_and_command_choices_hide_the_inventory() {
    let mut live = Live::default();
    let mut req = prep();
    let gd = season().modes.get("mode_single_20").unwrap();
    let skill = simcore_match::band_commands::skill_rows(&gd)
        .find(|s| s["effectId"].is_string())
        .unwrap();
    let bounty = gd.choices()["cards"]["bounty"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| {
            s["enemyKey"]
                .as_str()
                .is_some_and(|id| gd.enemy(id).is_some())
        })
        .unwrap();
    for (choice, expected) in [
        (
            json!({"kind":"personal","id":"offer","cards":[{"id":bounty["effectId"],"enemyKey":bounty["enemyKey"]}]}),
            json!([["pickPersonalChoice", 0, "offer"]]),
        ),
        (
            json!({"kind":"command","id":"draft","cards":[{"effectId":skill["effectId"]}]}),
            json!([["pickCommand", "draft", 0]]),
        ),
    ] {
        req["game_id"] = choice["kind"].clone();
        req["view"]["choice"] = choice;
        let result = live.request(season(), &req).unwrap();
        assert_eq!(result["phase"], "prep");
        assert_eq!(result["legal"], expected);
        assert_eq!(result["observation"]["self"]["canArrange"], false);
        assert!(
            live.request(season(), &plan(&result["decision_id"]))
                .is_err()
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn boss_sides_are_explicit_and_not_carried_to_the_next_round() {
    let mut live = Live::default();
    let mut req = prep();
    let gd = season().modes.get("mode_single_20").unwrap();
    req["view"]["round"] = gd.boss_round().into();
    assert!(live.request(season(), &req).is_err());
    for side in ["bossL", "bossR"] {
        req["view"]["self"]["deployField"] = side.into();
        let r = live.request(season(), &req).unwrap();
        assert_eq!(r["observation"]["self"]["deployField"], side);
    }
    req["view"]["round"] = 1.into();
    assert!(live.request(season(), &req).is_err());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_leader_page_of_a_team_never_becomes_the_own_life() {
    let gd = season().modes.get("mode_multi_abyss").unwrap();
    let mut live = Live::default();
    let mut req = prep();
    req["mode"] = "mode_multi_abyss".into();
    req["seats"] = 4.into();
    req["seat"] = 1.into();
    for (round, page) in [(13, 12.), (14, 40.), (15, 25.)] {
        req["view"]["round"] = round.into();
        req["view"]["self"]["lp"] = page.into();
        // The price drops by one each round.
        req["view"]["self"]["shop"]["upgradePrice"] = json!(17 - round);
        if gd.is_leader_round(round) {
            req["view"]["self"]["deployField"] = "bossL".into();
        }
        let frame = live.request(season(), &req).unwrap();
        assert_eq!(frame["status"], "read", "{round}: {frame}");
        let leader = gd.is_leader_round(round);
        let seen = &frame["observation"];
        let own = if leader { Value::Null } else { json!(page) };
        assert_eq!((&seen["self"]["lp"], &seen["teamLp"]), (&own, &if leader { json!(page) } else { Value::Null }));
        let book = live.book.as_ref().unwrap();
        assert_eq!(book.player.lp, 12.);
        let reading = live.current.as_ref().unwrap();
        assert_eq!(reading.game.team_life(), page);
        let state = replay::freeze(&reading.game, 1, &frame["observation"]);
        assert_eq!(state["hp"], page);

        // The life stays with the round through a restart of the program.
        let saved = live
            .request(season(), &json!({"op":"live_export","game_id":"test"}))
            .unwrap();
        live = Live::default();
        live.request(
            season(),
            &json!({"op":"live_import","game_id":"test","snapshot":saved["snapshot"]}),
        )
        .unwrap();
        assert_eq!(
            live.request(season(), &req).unwrap()["observation"],
            frame["observation"]
        );

        let end = json!({"decision_id":live.id,"action":["end"]});
        let battle = json!({"op":"live_view","game_id":"test","mode":"mode_multi_abyss","seats":4,"seat":1,
            "view":{"round":round,"battle":true},"confirm":end});
        assert_eq!(
            live.request(season(), &battle).unwrap()["status"],
            "confirmed"
        );
        let done = json!({"op":"live_battle","game_id":"test","seat":1,"round":round,
            "result":{"leaks":0},"victory":gd.is_leader_round(round).then_some(true)});
        let unknown = live.request(season(), &done).unwrap()["unknown"].clone();
        let unread = if leader { "/teamLp" } else { "/self/lp" };
        assert!(unknown.as_array().unwrap().contains(&json!(unread)), "{unknown}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hp_exchange_requires_a_known_lower_living_ally() {
    let mut req = prep();
    req["mode"] = json!("mode_multi_normal");
    req["seats"] = 2.into();
    req["view"]["round"] = 4.into();
    let me = &mut req["view"]["self"];
    me["lp"] = 1.into();
    me["command"] =
        json!({"effectId":"aceffect_band_94","currentCost":0,"usesLeft":1});
    let check = |req: &Value, usable: Option<bool>| {
        let allowed = usable == Some(true);
        let mut live = Live::default();
        let r = live.request(season(), req).unwrap();
        assert_eq!(
            r["legal"]
                .as_array()
                .unwrap()
                .contains(&json!(["useCommand", "aceffect_band_94", {}])),
            allowed
        );
        assert_eq!(r["observation"]["self"]["command"]["usable"], json!(usable));
        assert_eq!(
            r["observation"]["self"]["command"]["targets"]
                .as_array()
                .unwrap()
                .len(),
            usize::from(allowed)
        );
        assert_eq!(
            r["observation"]["self"]["overflowWarning"],
            req["view"]["self"]["overflowWarning"]
        );
    };
    req["view"]["allies"] = json!([{"seat":1,"alive":true,"lp":10}]);
    check(&req, Some(false));
    req["view"]["self"]["lp"] = 11.into();
    req["view"]["self"]["overflowWarning"] = true.into();
    check(&req, Some(true));
    req["view"]["self"]["command"]["cooldown"] = 2.into();
    check(&req, Some(false));
    req["view"]["self"]["command"]["cooldown"] = 0.into();
    req["seats"] = 3.into();
    check(&req, None);
    req["seats"] = 2.into();
    for panel in [
        json!([{"seat":1,"alive":false,"lp":0}]),
        json!([{"seat":1,"alive":true,"lp":11}]),
    ] {
        req["view"]["allies"] = panel;
        check(&req, Some(false));
    }
    for panel in [
        Value::Null,
        json!([]),
        json!([{"seat":1,"alive":true}]),
        json!([{"seat":1,"lp":1}]),
        json!([{"seat":1,"alive":true,"lp":0}]),
        json!([{"seat":1,"alive":false,"lp":2}]),
    ] {
        req["view"]["allies"] = panel;
        check(&req, None);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn observed_controls_bound_single_drags_and_band_choices() {
    let mut live = Live::default();
    let mut req = prep();
    let frame = live.request(season(), &req).unwrap();
    let mut drag = json!({"op":"live_plan","game_id":"test","seat":0,"decision_id":frame["decision_id"],
        "action":["deploy",1,9,3,"RIGHT"]});
    let expected = live
        .request(season(), &plan(&frame["decision_id"]))
        .unwrap();
    assert_eq!(live.request(season(), &drag).unwrap(), expected);
    let mut mixed = drag.clone();
    mixed["layout"] = Value::Null;
    assert!(live.request(season(), &mixed).is_err());
    req["view"]["self"]["canArrange"] = false.into();
    let blocked = live.request(season(), &req).unwrap();
    assert_eq!(blocked["observation"]["self"]["moves"], json!([]));
    assert!(live.request(season(), &drag).is_err());
    drag["decision_id"] = blocked["decision_id"].clone();
    assert!(live.request(season(), &drag).is_err());
    let gd = season().modes.get("mode_single_20").unwrap();
    let first = gd.band_ids()[0];
    req["view"] = json!({"round":0,"choice":{"kind":"band","order":[0],"idx":0,
        "skipsLeft":0,"picks":[],"available":[first]}});
    let frame = live.request(season(), &req).unwrap();
    assert_eq!(frame["legal"], json!([["pickBand", first]]));
    assert!(frame["observation"]["disabledBonds"].is_null());
    for invalid in [
        json!([]),
        json!([first, first]),
        json!(["not_in_season"]),
        Value::Null,
    ] {
        req["view"]["choice"]["available"] = invalid;
        assert!(live.request(season(), &req).is_err());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn resolving_two_masters_uses_confirmed_stock_before_an_unknown_board_copy() {
    let mut live = Live::default();
    let mut req = prep();
    let me = &mut req["view"]["self"];
    let wolf = "token_10028_vigil_wolf";
    me["board"] = json!([
        {"row":10,"col":4,"kind":"chess","id":"chess_char_3_14_a","dir":"RIGHT","uid":2,"items":[]},
        {"row":11,"col":4,"kind":"chess","id":"chess_char_3_14_a","dir":"RIGHT","uid":3,"items":[]},
        {"row":10,"col":6,"kind":"token","id":wolf,"uid":4,"dir":"RIGHT"}
    ]);
    me["hand"] = json!([{"kind":"token","id":wolf,"uid":5,"owner":3}]);
    let frame = live.request(season(), &req).unwrap();
    let tokens = frame["observation"]["self"]["board"].as_array().unwrap();
    assert_eq!(tokens.iter().find(|p| p["uid"] == 4).unwrap()["owner"], 2);
    let action = json!({"op":"live_plan","seat":0,"game_id":"test","decision_id":frame["decision_id"],"action":["withdraw",4]});
    let step = &live.request(season(), &action).unwrap()["steps"][0];
    assert_eq!(step["owner"], 2);
    assert_ne!(step["idx"], 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ending_a_solo_preparation_returns_the_whole_position() {
    let mut live = Live::default();
    let mut req = prep();
    let end = |id: &Value| json!({"op":"live_project","game_id":"test","seat":0,"decision_id":id,"action":["end"]});
    let wave =
        json!([{"enemyKey":"enemy_1007_slime","gate":"upper","count":4,"t":0,"source":"wave"}]);
    req["view"]["nextEnemies"] = wave.clone();
    let id = live.request(season(), &req).unwrap()["decision_id"].clone();
    let replay = live.request(season(), &end(&id)).unwrap()["replay"].take();
    assert_eq!(replay["map"], "act3autochess_m02");
    assert_eq!(
        (&replay["round"], &replay["funds"]),
        (&json!(1), &json!(4.))
    );
    assert_eq!(replay["hand"][0]["uid"], 1);
    // The bounties of a match joined midway are unknown, and with them the wave.
    assert!(replay["wave"].is_null());
    req["view"]["activeBounties"] = json!([]);
    let id = live.request(season(), &req).unwrap()["decision_id"].clone();
    let replay = live.request(season(), &end(&id)).unwrap()["replay"].take();
    assert_eq!(replay["wave"], wave);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn projection_preserves_the_current_view() {
    let mut live = Live::default();
    let screen = prep();
    let id = live.request(season(), &screen).unwrap()["decision_id"].clone();
    let query = json!({"op":"live_project","game_id":"test","seat":0,"decision_id":id,"action":["deploy",1,9,3,"RIGHT"]});
    let projected = live.request(season(), &query).unwrap();
    assert_eq!(projected["expected"]["self"]["board"][0]["uid"], 1);
    assert_eq!(
        live.request(season(), &plan(&id)).unwrap()["steps"][0]["op"],
        "deploy"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_unsupported_turn_gets_two_legal_moves_or_no_route() {
    let mut req = prep();
    let me = &mut req["view"]["self"];
    let mut p = me["hand"][0].take();
    p["row"] = 9.into();
    p["col"] = 3.into();
    p["dir"] = "RIGHT".into();
    me["board"] = json!([p]);
    let mut live = Live::default();
    let frame = live.request(season(), &req).unwrap();
    let mut q = json!({"op":"live_plan","seat":0,"game_id":"test","decision_id":frame["decision_id"],"action":["turn",1,9,3,"LEFT"],"unsupported":["turn"]});
    let steps = live.request(season(), &q).unwrap();
    assert_eq!(steps["steps"].as_array().unwrap().len(), 2);
    assert_eq!(steps["steps"][0]["op"], "move");
    assert_eq!(
        steps["steps"][1],
        json!({"op":"move","uid":1,"row":9,"col":3,"dir":"LEFT"})
    );
    req["view"]["self"]["deployMap"] = json!([{"row":9,"col":3,"position":"melee"}]);
    q["decision_id"] = live.request(season(), &req).unwrap()["decision_id"].clone();
    assert!(live.request(season(), &q).is_err());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_nameplate_uses_the_season_level_and_tier() {
    let mut live = Live::default();
    let mut req = json!({"op":"live_detail","mode":"mode_single_20","id":"chess_char_1_01_a","level":50,"tier":1});
    let got = live.request(season(), &req).unwrap();
    assert_eq!(got["id"], "chess_char_1_01_b");
    req["tier"] = 2.into();
    assert!(live.request(season(), &req).is_err());
}

#[path = "paired.rs"]
mod paired;

#[path = "stops.rs"]
mod stops;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn contradictory_or_unchanged_receipts_do_not_spend_the_decision() {
    let mut live = Live::default();
    let mut req = prep();
    let frame = live.request(season(), &req).unwrap();
    let snapshot = json!({"op":"live_export","game_id":"test"});
    let original = live.request(season(), &snapshot).unwrap();
    req["view"]["self"]["lp"] = json!(17);
    req["view"]["self"]["hand"] = json!([]);
    let bad = live.request(season(), &req).unwrap();
    assert_eq!(bad["status"], "conflict");
    assert_eq!(bad["paths"], json!(["/self/lp", "/self/hand"]));
    req = prep();
    req["confirm"] = json!({"decision_id":frame["decision_id"],"action":["buy",0]});
    assert_eq!(live.request(season(), &req).unwrap()["status"], "waiting");
    req["view"]["self"]["funds"] = json!(19);
    assert_eq!(live.request(season(), &req).unwrap()["status"], "conflict");
    assert_eq!(live.request(season(), &snapshot).unwrap(), original);
    req["view"]["self"]["funds"] = json!(2);
    req["view"]["self"]["shop"]["slots"] = json!([null]);
    req["view"]["self"]["hand"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"chess","id":"chess_char_1_02_a","items":[],"uid":91}));
    let receipt = live.request(season(), &req).unwrap();
    assert_eq!(receipt["status"], "confirmed");
    let card = &receipt["observation"]["self"]["shop"]["slots"][0];
    assert_eq!(card["id"], "chess_char_1_02_a");
    assert_eq!(card["sold"], true);
    assert!(
        !receipt["legal"]
            .as_array()
            .unwrap()
            .contains(&json!(["buy", 0]))
    );
    assert!(live.request(season(), &req).is_err());
    req.as_object_mut().unwrap().remove("confirm");
    let reread = live.request(season(), &req).unwrap();
    assert_eq!(&reread["observation"]["self"]["shop"]["slots"][0], card);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn training_icon_may_be_in_the_normal_panel_but_must_be_present() {
    for (id, key, ok) in [
        ("enemyeffect_5_1", "enemy_1007_slime", true),
        ("enemyeffect_5_1", "enemy_1041_lazerd_2", false),
        ("enemyeffect_2", "enemy_1041_lazerd_2", false),
    ] {
        let mut live = Live::default();
        let mut req = prep();
        req["view"]["activeBounties"] = json!([{"id":id,"roundsLeft":1}]);
        req["view"]["bountyKeys"] = json!([]);
        req["view"]["enemyKinds"] = json!([key]);
        let reply = live.request(season(), &req).unwrap();
        if ok {
            assert_eq!(reply["status"], "read");
            req["view"]["bountyKeys"] = json!([[key]]);
            assert_eq!(live.request(season(), &req).unwrap()["status"], "read");
        } else {
            assert_eq!(reply["paths"], json!(["/bountyKeys"]));
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn missing_end_and_unknown_result_preserve_the_next_round() {
    let mut live = Live::default();
    let mut req = prep();
    req["view"]["activeBounties"] = json!([]);
    req["view"]["nextEnemies"] = json!([{"count":4}]);
    live.request(season(), &req).unwrap();
    req["view"]["bountyKeys"] = json!([["unexpected"]]);
    assert_eq!(
        live.request(season(), &req).unwrap()["paths"],
        json!(["/bountyKeys"])
    );
    req["view"]["bountyKeys"] = json!([]);
    let mut battle = json!({"op":"live_battle","game_id":"test","seat":0,"round":1,"result":{"leaks":null,"totals":[5]}});
    let report = live.request(season(), &battle).unwrap();
    assert_eq!(report["issues"], json!(["enemyTotal"]));
    assert!(live.request(season(), &battle).is_err());
    req["verified"] = json!(["/self/shop/upgradePrice"]);
    req["view"]["round"] = json!(2);
    req["view"]["self"]["funds"] = json!(9);
    let frame = live.request(season(), &req).unwrap();
    assert_eq!(frame["status"], "read", "{frame}");
    let me = &frame["observation"]["self"];
    assert!(frame["observation"]["lastBattle"].is_null() && me["perfectStreak"].is_null());
    assert_eq!(me["funds"], 9.);
    assert!(me["roundGained"].is_number() && me["pendingFunds"].is_number());
    battle["round"] = json!(2);
    battle["result"] = json!({"leaks":1});
    live.request(season(), &battle).unwrap();
    req["view"]["round"] = json!(3);
    req["verified"] = json!(["/self/lp", "/self/funds", "/self/shop/upgradePrice"]);
    let next = live.request(season(), &req).unwrap();
    assert_eq!(next["observation"]["lastBattle"]["leaks"], 1);
    assert_eq!(
        next["observation"]["self"]["perfectStreak"].as_f64(),
        Some(0.)
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn both_boss_fields_settle_like_the_simulation() {
    use simcore_match::fields::FieldSettlement;
    let gd = season().modes.get("mode_single_20").unwrap();
    let mut live = Live::default();
    for (r, side, won) in [
        (gd.boss_round(), "bossL", true),
        (gd.hidden_round().unwrap(), "bossR", false),
    ] {
        let mut req = prep();
        req["view"]["round"] = json!(r);
        req["view"]["self"]["deployField"] = json!(side);
        req["verified"] = json!(["/self/funds", "/self/shop/upgradePrice"]);
        let frame = live.request(season(), &req).unwrap();
        assert_eq!(frame["status"], "read", "{frame}");
        if !won {
            assert_eq!(
                frame["observation"]["lastBattle"],
                json!({"round":gd.boss_round(),"leaks":0,"perfect":null})
            );
        }
        let current = live.current.as_ref().unwrap();
        let mut sim = simcore_match::flow::phases::Flow::observed_action(
            current.game.clone(),
            0,
            current.kind,
            &json!(["end"]),
        )
        .unwrap();
        sim.state.last_results.clear();
        sim.state.boss_pool = json!({"hp":if won {0}else{1}});
        let pid = sim.players[0].player_id.clone();
        let result = json!({"perfect":true,"leaked":[],"coins":3,"killed":5});
        let field = FieldSettlement::new(
            json!({"perPlayer":{(pid.as_str()):result}}).into(),
            [pid.as_str()].into_iter(),
        );
        sim.settle_final(&[field]);
        req["view"] = json!({"round":r,"battle":true});
        req["confirm"] = json!({"decision_id":frame["decision_id"],"action":["end"]});
        assert_eq!(live.request(season(), &req).unwrap()["status"], "confirmed");
        let mut battle =
            json!({"op":"live_battle","game_id":"test","seat":0,"round":r,"result":result});
        assert!(live.request(season(), &battle).is_err());
        battle["victory"] = json!(won);
        live.request(season(), &battle).unwrap();
        let ps = &live.book.as_ref().unwrap().player;
        assert_eq!(ps.pending_funds, sim.players[0].pending_funds);
        assert_eq!(ps.credited_kills, sim.players[0].credited_kills);
        assert_eq!(ps.bounties, sim.players[0].bounties);
    }
}

/// A battle report without coins leaves the reward of kills that no own bounty shows.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn unreported_kill_rewards_are_read_from_the_next_view() {
    let funds = |mode: &str, seats: usize, strategy: &str| {
        let mut live = Live::default();
        let mut req = prep();
        req["mode"] = json!(mode);
        req["seats"] = json!(seats);
        req["view"]["round"] = json!(5);
        req["view"]["activeBounties"] = json!([]);
        req["view"]["self"]["strategy"] = json!(strategy);
        let battle = json!({"op":"live_battle","game_id":"test","seat":0,"round":5,
            "result":{"leaks":0}});
        let frame = live.request(season(), &req).unwrap();
        let mut end = req.clone();
        end["view"] = json!({"round":5,"battle":true});
        end["confirm"] = json!({"decision_id":frame["decision_id"],"action":["end"]});
        assert_eq!(live.request(season(), &end).unwrap()["status"], "confirmed");
        // As if tracked from round 1.
        live.book.as_mut().unwrap().unknown.clear();
        live.request(season(), &battle).unwrap();
        req["view"]["round"] = json!(6);
        req["view"]["self"]["funds"] = json!(40);
        let next = live.request(season(), &req).unwrap();
        !next["paths"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|p| p == "/self/funds")
    };
    assert!(funds("mode_multi_hard", 4, "band_limit"));
    assert!(!funds("mode_single_20", 1, "band_limit"));
    assert!(funds("mode_single_20", 1, "band_ducklord"));
}

#[test]
fn all_visible_balances_produce_individual_conflict_paths() {
    let expected = json!({"self":{
        "command":{"cooldown":3,"usable":false},"bonds":[{"bondId":"arcaneShip","layers":2}],
        "shop":{"level":2,"refreshPrice":1,"slots":[{"kind":"item","id":"x","price":4}]}
    },"activeBounties":[{"id":"a","roundsLeft":2}]});
    let seen = json!({"self":{
        "command":{"cooldown":0,"lit":true},"bonds":[{"bondId":"arcaneShip","layers":7}],
        "shop":{"level":4,"refreshPrice":2,"slots":[{"kind":"item","id":"x","price":3}]}
    },"activeBounties":[]});
    let bad = projection::compare(&expected, &seen, &Default::default());
    let paths: Vec<_> = bad.iter().map(|x| x["path"].as_str().unwrap()).collect();
    assert_eq!(
        paths,
        [
            "/self/bonds/arcaneShip",
            "/self/shop/level",
            "/self/shop/refreshPrice",
            "/self/shop/slots",
            "/self/command/usable",
            "/self/command/cooldown",
            "/activeBounties"
        ]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rechecked_command_counters_correct_the_book_without_faking_a_cast() {
    let mut live = Live::default();
    let mut req = prep();
    req["view"]["self"]["strategy"] = json!("band_transfer");
    req["view"]["self"]["command"] = json!({"effectId":"aceffect_band_92","usesLeft":1});
    let first = live.request(season(), &req).unwrap();
    assert_eq!(first["observation"]["self"]["command"]["usesLeft"], 1.);
    req["view"]["self"]["command"]["usesLeft"] = json!(0);
    let bad = live.request(season(), &req).unwrap();
    assert_eq!(bad["paths"], json!(["/self/command/usesLeft"]));
    req["verified"] = bad["paths"].clone();
    let corrected = live.request(season(), &req).unwrap();
    assert_eq!(corrected["observation"]["self"]["command"]["usesLeft"], 0.);
    assert_eq!(corrected["observation"]["self"]["command"]["usable"], false);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_confirmed_cast_keeps_its_gear_when_its_mark_is_read_back() {
    let mut live = Live::default();
    let mut req = prep();
    let gear = "chess_item_1_01_e_a";
    let me = &mut req["view"]["self"];
    me["strategy"] = json!("band_pudd");
    me["command"] = json!({"lit":true});
    me["shop"]["slots"] = json!([null, null, null, {"kind":"item","id":gear,"price":1}]);
    let frame = live.request(season(), &req).unwrap();
    let cast = frame["legal"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a[0] == "useCommand")
        .unwrap();
    req["confirm"] = json!({"decision_id":frame["decision_id"],"action":cast});
    let me = &mut req["view"]["self"];
    me["funds"] = json!(3);
    me["shop"]["slots"][3] = Value::Null;
    me["command"] = json!({"lit":false});
    let receipt = live.request(season(), &req).unwrap();
    assert_eq!(receipt["status"], "confirmed", "{receipt}");
    req.as_object_mut().unwrap().remove("confirm");
    req["view"]["commandMarks"] = json!([{"tag":"eff_band24"}]);
    live.request(season(), &req).unwrap();
    let marks = &live.book.as_ref().unwrap().player.command_marks;
    assert_eq!(marks[0]["itemId"], gear);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_page_that_an_item_opens_confirms_putting_it_on() {
    let mut live = Live::default();
    let mut req = prep();
    let me = &mut req["view"]["self"];
    me["strategy"] = json!("band_limit");
    let hand = me["hand"].as_array_mut().unwrap();
    hand.push(json!({"uid":2,"kind":"item","id":"chess_item_5_06_e_a"}));
    let frame = live.request(season(), &req).unwrap();
    let confirm = json!({"decision_id":frame["decision_id"],"action":["equip",2,1]});
    let gd = season().modes.get("mode_single_20").unwrap();
    let skill = simcore_match::band_commands::skill_rows(&gd)
        .find(|s| s["effectId"].is_string())
        .unwrap();
    let mut page = json!({"op":"live_view","game_id":"test","mode":"mode_single_20","seats":1,"seat":0,
        "confirm":confirm,"view":{"round":1,"map":"act3autochess_m02",
            "choice":{"kind":"personal","id":"dice","cards":[]}}});
    assert_eq!(live.request(season(), &page).unwrap()["status"], "waiting");
    page["view"]["choice"] =
        json!({"kind":"command","id":"dice","cards":[{"effectId":skill["effectId"]}]});
    let receipt = live.request(season(), &page).unwrap();
    assert_eq!(receipt["status"], "confirmed", "{receipt}");
    assert_eq!(receipt["legal"], json!([["pickCommand", "dice", 0]]));
    let hand = &receipt["observation"]["self"]["hand"];
    assert!(!hand.as_array().unwrap().iter().any(|p| p["uid"] == 2), "{hand}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_random_gain_keeps_the_hidden_state_of_the_operator_in_view() {
    let key = "garrison:upgrade:chess_char_2_08_a:SERVER_GAIN_FREE_REFRESH_UPGRADE_COUNT";
    let mut counted = vec![];
    for (gain, free) in [("chess_char_2_08_a", 1), ("chess_char_1_18_a", 0)] {
        let mut live = Live::default();
        let mut req = prep();
        req["view"]["self"]["hand"] = json!([
            {"uid":1,"kind":"chess","id":"chess_char_3_13_a","items":[]},
            {"uid":2,"kind":"item","id":"chess_item_2_06_e_a"}]);
        req["view"]["self"]["shop"]["level"] = json!(3);
        let frame = live.request(season(), &req).unwrap();
        req["confirm"] = json!({"decision_id":frame["decision_id"],"action":["equip",2,1]});
        let me = &mut req["view"]["self"];
        me["hand"] = json!([
            {"uid":1,"kind":"chess","id":"chess_char_3_13_a","items":[]},
            {"uid":3,"kind":"chess","id":gain,"items":[]}]);
        me["shop"]["freeRefreshes"] = json!(free);
        me["shop"]["refreshPrice"] = json!(1 - free);
        let receipt = live.request(season(), &req).unwrap();
        assert_eq!(receipt["status"], "confirmed", "{gain}: {receipt}");
        assert!(
            !receipt["unknown"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p.as_str().unwrap().starts_with("/hidden")),
            "{gain}: {}",
            receipt["unknown"]
        );
        let snap = live
            .request(season(), &json!({"op":"live_export","game_id":"test"}))
            .unwrap();
        let book: Value = serde_json::from_str(snap["snapshot"].as_str().unwrap()).unwrap();
        counted.push(!book["player"]["counters"][key].is_null());
    }
    assert_eq!(counted, [true, false]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_doubly_checked_reading_does_not_hide_which_roll_came_up() {
    for gain in 1..=6 {
        let mut live = Live::default();
        let mut req = prep();
        req["view"]["self"]["strategy"] = json!("band_fund");
        req["view"]["self"]["command"] = json!({"lit":true});
        let frame = live.request(season(), &req).unwrap();
        req["confirm"] =
            json!({"decision_id":frame["decision_id"],"action":["useCommand","aceffect_band_80",{}]});
        let me = &mut req["view"]["self"];
        me["funds"] = json!(me["funds"].as_i64().unwrap() + gain);
        me["command"]["lit"] = json!(false);
        me["shop"]["upgradePrice"] = json!(3);
        req["verified"] = json!(["/self/shop/upgradePrice"]);
        let receipt = live.request(season(), &req).unwrap();
        assert_eq!(receipt["status"], "confirmed", "{receipt}");
        assert_eq!(receipt["observation"]["self"]["command"]["cooldown"], gain as f64);
        assert_eq!(receipt["unknown"], frame["unknown"]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hidden_state_that_no_roll_settles_keeps_its_last_known_value() {
    let mut live = Live::default();
    live.request(season(), &prep()).unwrap();
    let mut old = live.book.unwrap().player;
    old.counters.insert("known".into(), json!(2));
    let mut player = old.clone();
    player.counters.insert("known".into(), json!(5));
    player.counters.insert("new".into(), json!(1));
    let paths = ["/hidden/counters/known", "/hidden/counters/new"];
    ledger::keep_known(&mut player, &old, &paths.map(String::from).into()).unwrap();
    assert_eq!(player.counters["known"], 2);
    assert!(!player.counters.contains_key("new"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn survivors_and_temporary_layers_that_were_not_read_leave_the_layers_open() {
    let bond = "/self/bonds/ursusShip";
    for (extra, open) in [
        (json!({}), true),
        (json!({"unitsEnd":[]}), true),
        (json!({"unitsEnd":[],"tempLayerGains":{}}), false),
    ] {
        let mut live = Live::default();
        let mut req = prep();
        let me = &mut req["view"]["self"];
        me["hand"] = json!([]);
        me["slotsLeft"] = json!(5);
        me["board"] = [("chess_char_1_01_a", 5), ("chess_char_1_16_a", 6), ("chess_char_3_03_a", 4)]
            .iter()
            .map(|(id, col)| json!({"uid":col-4+1,"kind":"chess","id":id,"items":[],"row":10,"col":col,"dir":"RIGHT"}))
            .collect();
        me["bonds"] = json!([{"bondId":"ursusShip","layers":0}]);
        let frame = live.request(season(), &req).unwrap();
        assert_eq!(frame["observation"]["self"]["board"].as_array().unwrap().len(), 3, "{frame}");
        let mut result = json!({"leaks":0,"layerGains":{}});
        result.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let report = live
            .request(season(), &json!({"op":"live_battle","game_id":"test","seat":0,"round":1,"result":result}))
            .unwrap();
        assert_eq!(report["unknown"].as_array().unwrap().contains(&json!(bond)), open, "{report}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_command_with_an_unread_past_is_not_offered() {
    let offered = |frame: &Value| {
        let legal = frame["legal"].as_array().unwrap();
        legal.iter().any(|a| a[0] == "useCommand")
    };
    let has = |frame: &Value, path: &str| {
        frame["unknown"].as_array().unwrap().iter().any(|p| p == path)
    };
    for (band, path) in [
        ("band_copy", "/self/command/usesLeft"),
        ("band_fund", "/self/command/cooldown"),
    ] {
        let mut live = Live::default();
        let mut req = prep();
        req["view"]["self"]["strategy"] = json!(band);
        let frame = live.request(season(), &req).unwrap();
        assert!(!offered(&frame) && has(&frame, path), "{frame}");
        assert!(frame["observation"]["self"]["command"]["usable"].is_null());
        assert!(frame["observation"].pointer(path).unwrap().is_null());
        let frame = live.request(season(), &req).unwrap();
        assert!(!offered(&frame) && has(&frame, path), "{frame}");
        req["view"]["self"]["command"] = json!({"lit":true});
        let frame = live.request(season(), &req).unwrap();
        assert!(offered(&frame) && !has(&frame, path), "{frame}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_shop_first_seen_midway_keeps_its_layout_and_its_freeze() {
    let gd = season().modes.get("mode_single_20").unwrap();
    let layout = gd.shop_slots(1);
    let card = |id: &str| json!({"kind":"chess","id":id,"price":1});
    let mut slots = vec![card("chess_char_1_02_a"); layout["chess"].as_u64().unwrap() as usize];
    slots.push(json!({"kind":"item","id":"chess_item_1_01_e_a","price":1}));
    let mut live = Live::default();
    let mut req = prep();
    let shop = &mut req["view"]["self"]["shop"];
    shop["slots"] = json!(slots);
    shop["frozen"] = json!(true);
    shop["slots"][0]["frozen"] = json!(false);
    let frame = live.request(season(), &req).unwrap();
    let frozen = |frame: &Value| {
        assert_eq!(frame["status"], "read", "{frame}");
        let slots = frame["observation"]["self"]["shop"]["slots"].as_array().unwrap();
        slots.iter().map(|s| s["frozen"] == true).collect::<Vec<_>>()
    };
    let mut want = vec![true; slots.len()];
    want[0] = false;
    assert_eq!(frozen(&frame), want);
    req["view"]["self"]["shop"]["slots"][0]["frozen"] = Value::Null;
    let frame = live.request(season(), &req).unwrap();
    assert_eq!(frozen(&frame), want);
    let plan = live
        .request(
            season(),
            &json!({"op":"live_project","game_id":"test","seat":0,
                "decision_id":frame["decision_id"],"action":["levelUp"]}),
        )
        .unwrap();
    let next = plan["expected"]["self"]["shop"]["slots"].as_array().unwrap();
    let after = gd.shop_slots(2);
    assert_eq!(next.len() as u64, after["chess"].as_u64().unwrap() + after["item"].as_u64().unwrap());
    assert_eq!(next[after["chess"].as_u64().unwrap() as usize]["kind"], "item", "{next:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_counter_of_a_team_leader_battle_adds_up_every_living_seat() {
    let kinds = ["enemy_9021_acduml", "enemy_1381_winman", "enemy_1209_sfden_2", "enemy_9023_acdums"];
    let issues = |total: i32, allies: Value| {
        let mut live = Live::default();
        let mut req = prep();
        req["mode"] = "mode_multi_normal".into();
        req["seats"] = 4.into();
        let view = &mut req["view"];
        view["round"] = 14.into();
        view["boss"] = "boss_3".into();
        view["self"]["deployField"] = "bossL".into();
        view["enemyKinds"] = json!(kinds);
        view["bountyKeys"] = json!([]);
        view["allies"] = allies;
        let frame = live.request(season(), &req).unwrap();
        assert!(frame["observation"]["nextEnemies"].is_array(), "{frame}");
        let done = json!({"op":"live_battle","game_id":"test","seat":0,"round":14,
            "result":{"leaks":0,"totals":[total]},"victory":true});
        live.request(season(), &done).unwrap()["issues"].clone()
    };
    let allies = json!([{"seat":1,"alive":true,"lp":5},{"seat":2,"alive":true,"lp":5},
        {"seat":3,"alive":false,"lp":0}]);
    assert_eq!(issues(55, allies.clone()), json!([]));
    assert_eq!(issues(19, allies), json!(["enemyTotal"]));
    assert_eq!(issues(55, Value::Null), json!([]));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_card_page_shows_the_bonds_of_the_board_with_their_last_known_layers() {
    let mut live = Live::default();
    let mut req = prep();
    let on = |uid: i32, id: &str, col: i32| json!({"uid":uid,"kind":"chess","id":id,"items":[],"row":10,"col":col,"dir":"RIGHT"});
    let me = &mut req["view"]["self"];
    me["hand"] = json!([]);
    // One of the three turns temporary layers into lasting ones as the battle ends.
    me["board"] = json!([
        on(1, "chess_char_1_01_a", 3),
        on(2, "chess_char_1_16_a", 4),
        on(3, "chess_char_2_20_a", 5)
    ]);
    me["bonds"] = json!([{"bondId":"ursusShip","layers":10}]);
    let rest = live.request(season(), &req).unwrap();
    let ursus = |frame: &Value| {
        let rows = frame["observation"]["self"]["bonds"].as_array().expect("bonds are known");
        rows.iter().find(|b| b["bondId"] == "ursusShip").unwrap().clone()
    };
    let before = ursus(&rest);
    assert_eq!((&before["count"], &before["active"]), (&json!(3), &json!(true)));
    let report = json!({"op":"live_battle","game_id":"test","seat":0,"round":1,"result":{"leaks":0}});
    live.request(season(), &report).unwrap();
    let card = json!({"op":"live_view","game_id":"test","mode":"mode_single_20","seats":1,"seat":0,
        "view":{"round":2,"map":"act3autochess_m02","choice":{
            "kind":"card","order":[0],"idx":0,"family":"item","taken":[],
            "cards":[{"kind":"item","id":"chess_item_1_01_e_a"},{"kind":"item","id":"chess_item_1_02_e_a"}]}}});
    // A page that is read again says the same.
    for _ in 0..2 {
        let page = live.request(season(), &card).unwrap();
        assert_eq!(ursus(&page), before);
        let unknown = page["unknown"].as_array().unwrap();
        assert!(!unknown.contains(&json!("/self/bonds")));
        assert!(unknown.contains(&json!("/self/bonds/ursusShip")));
    }
    // What the battle gave is read on the next rest page, without a conflict.
    let mut next = req.clone();
    next["view"]["round"] = json!(2);
    next["view"]["self"]["bonds"][0]["layers"] = json!(14);
    next["verified"] = json!(["/self/shop/upgradePrice", "/self/funds"]);
    let frame = live.request(season(), &next).unwrap();
    assert_eq!(frame["status"], "read", "{frame}");
    assert_eq!(ursus(&frame)["layers"], 14.);
    assert!(!frame["unknown"].as_array().unwrap().contains(&json!("/self/bonds/ursusShip")));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_choice_page_over_the_rest_shows_the_bonds_and_pays_nothing_for_open_layers() {
    let gd = season().modes.get("mode_single_20").unwrap();
    let skill = simcore_match::band_commands::skill_rows(&gd)
        .find(|s| s["effectId"].is_string())
        .unwrap();
    let bounty = &gd.choices()["cards"]["bounty"][0];
    let on = |uid: i32, id: &str, col: i32| json!({"uid":uid,"kind":"chess","id":id,"items":[],"row":10,"col":col,"dir":"RIGHT"});
    for (choice, pick) in [
        (
            json!({"kind":"command","id":"draft","cards":[{"effectId":skill["effectId"]}]}),
            json!(["pickCommand", "draft", 0]),
        ),
        (
            json!({"kind":"personal","id":"offer",
                "cards":[{"id":bounty["effectId"],"enemyKey":bounty["enemyKey"]}]}),
            json!(["pickPersonalChoice", 0, "offer"]),
        ),
    ] {
        let mut live = Live::default();
        let mut req = prep();
        let me = &mut req["view"]["self"];
        me["strategy"] = json!("band_limit");
        me["hand"] = json!([]);
        me["board"] = json!([on(1, "chess_char_2_17_a", 3), on(2, "chess_char_3_16_a", 4)]);
        me["bonds"] = json!([{"bondId":"visiShip","layers":1}]);
        let visi = |frame: &Value| {
            let rows = frame["observation"]["self"]["bonds"].as_array().expect("bonds are known");
            rows.iter().find(|b| b["bondId"] == "visiShip").unwrap().clone()
        };
        let before = visi(&live.request(season(), &req).unwrap());
        assert_eq!((&before["active"], &before["layers"]), (&json!(true), &json!(1.)));
        let report = json!({"op":"live_battle","game_id":"test","seat":0,"round":1,"result":{"leaks":0}});
        live.request(season(), &report).unwrap();
        let mut page = req.clone();
        page["view"] = json!({"round":2,"map":"act3autochess_m02","choice":choice});
        let shown = live.request(season(), &page).unwrap();
        // The round start adds 7 for sure. The battle's own layers stay open.
        assert_eq!(visi(&shown)["count"], before["count"]);
        assert_eq!(visi(&shown)["active"], true);
        assert_eq!(visi(&shown)["layers"], 8.);
        let unknown = shown["unknown"].as_array().unwrap();
        assert!(!unknown.contains(&json!("/self/bonds")));
        assert!(unknown.contains(&json!("/self/bonds/visiShip")));
        let layers = live.current.as_ref().unwrap().shown_layers();
        assert_eq!(layers.get("visiShip"), Some(&Value::Null));
        let plan = json!({"op":"live_project","game_id":"test","seat":0,
            "decision_id":shown["decision_id"],"action":pick});
        let plan = live.request(season(), &plan).unwrap();
        assert!(plan["expected"]["self"]["bonds"].is_null());
        assert!(!plan["checks"].as_array().unwrap().contains(&json!("/self/bonds")));
        let paid = |live: &mut Live| {
            let counters = &live.book.as_ref().unwrap().player.counters;
            counters.get("bondaddon:visi:paid").and_then(Value::as_f64).unwrap_or_default()
        };
        assert_eq!(paid(&mut live), 0.);
        // The layers are at 15, so the step at 10 has been paid. The rest page is taken as it is.
        let mut rest = req.clone();
        rest["view"]["round"] = 2.into();
        rest["view"]["self"]["bonds"][0]["layers"] = 15.into();
        rest["view"]["self"]["funds"] = 9.into();
        rest["confirm"] = json!({"decision_id":shown["decision_id"],"action":pick});
        rest["verified"] = json!(["/self/hand", "/self/shop/upgradePrice"]);
        let reply = live.request(season(), &rest).unwrap();
        assert_eq!(reply["status"], "confirmed", "{reply}");
        assert_eq!(visi(&reply)["layers"], 15.);
        assert_eq!(reply["observation"]["self"]["funds"], 9.);
        assert!(!reply["unknown"].as_array().unwrap().contains(&json!("/self/bonds/visiShip")));
        assert_eq!(paid(&mut live), 1.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_card_page_gives_the_life_and_funds_that_it_shows() {
    for (mode, seats) in [("mode_single_20", 1), ("mode_multi_normal", 4)] {
        let team = seats > 1;
        let mut live = Live::default();
        let mut req = prep();
        req["mode"] = mode.into();
        req["seats"] = seats.into();
        live.request(season(), &req).unwrap();
        let report = json!({"op":"live_battle","game_id":"test","seat":0,"round":1,"result":{"leaks":0}});
        live.request(season(), &report).unwrap();
        let mut card = req.clone();
        card["view"] = json!({"round":2,"map":"act3autochess_m02","choice":{
            "kind":"card","order":[0],"idx":0,"family":"item","taken":[],
            "cards":[{"kind":"item","id":"chess_item_1_01_e_a"}]}});
        let values = |frame: &Value| {
            let me = &frame["observation"]["self"];
            [me["lp"].as_f64(), me["funds"].as_f64()]
        };
        let blank = live.request(season(), &card).unwrap();
        let [lp, funds] = values(&blank);
        assert_eq!((lp.is_none(), funds.is_none()), (team, true), "{blank}");
        let read = [lp.unwrap_or(7.), 6.];
        card["view"]["self"] = json!({"lp":team.then_some(7),"funds":read[1]});
        let page = live.request(season(), &card).unwrap();
        assert_eq!(page["status"], "read", "{page}");
        assert_eq!(values(&page), read.map(Some));
        for path in ["/self/lp", "/self/funds"] {
            assert!(!page["unknown"].as_array().unwrap().contains(&json!(path)));
        }
        card["view"]["self"]["funds"] = json!(read[1] + 3.);
        let reply = live.request(season(), &card).unwrap();
        assert_eq!(reply["status"], "conflict");
        assert_eq!(reply["paths"], json!(["/self/funds"]));
        card["verified"] = reply["paths"].clone();
        let page = live.request(season(), &card).unwrap();
        assert_eq!(values(&page), [Some(read[0]), Some(read[1] + 3.)]);
        // The rest page behind the draft is checked against what the card page gave.
        let mut rest = req.clone();
        rest["view"]["round"] = 2.into();
        rest["view"]["self"]["lp"] = read[0].into();
        rest["view"]["self"]["shop"]["upgradePrice"] = 3.into();
        for (funds, status) in [(read[1], "conflict"), (read[1] + 3., "read")] {
            rest["view"]["self"]["funds"] = funds.into();
            let reply = live.request(season(), &rest).unwrap();
            assert_eq!(reply["status"], status, "{reply}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn covered_inventory_uses_ledger_and_masks_unread_rolls() {
    let mut live = Live::default();
    let mut req = prep();
    req["view"]["self"]["strategy"] = json!("band_limit");
    let initial = live.request(season(), &req).unwrap();
    let gd = season().modes.get("mode_single_20").unwrap();
    let skill = simcore_match::band_commands::skill_rows(&gd)
        .find(|s| s["effectId"].is_string())
        .unwrap();
    req["view"].as_object_mut().unwrap().remove("self");
    req["view"]["choice"] =
        json!({"kind":"command","id":"draft","cards":[{"effectId":skill["effectId"]}]});
    assert!(Live::default().request(season(), &req).is_err());
    let book = live.book.as_mut().unwrap();
    book.visible = Value::Null;
    book.unread.insert("/self/shop/slots".into());
    let covered = live.request(season(), &req).unwrap();
    assert_eq!(covered["legal"], json!([["pickCommand", "draft", 0]]));
    assert_eq!(
        covered["observation"]["self"]["funds"],
        initial["observation"]["self"]["funds"]
    );
    assert_eq!(
        covered["observation"]["self"]["hand"],
        initial["observation"]["self"]["hand"]
    );
    assert!(covered["observation"]["self"]["shop"]["slots"].is_null());
    assert!(
        covered["unknown"]
            .as_array()
            .unwrap()
            .contains(&json!("/self/shop/slots"))
    );
    assert!(
        live.book
            .as_ref()
            .unwrap()
            .unread
            .contains("/self/shop/slots")
    );
    let mut same = req.clone();
    same["confirm"] = json!({"decision_id":covered["decision_id"],"action":covered["legal"][0]});
    assert_eq!(live.request(season(), &same).unwrap()["status"], "waiting");
    let mut later = same.clone();
    later["view"]["round"] = json!(2);
    later["view"]["choice"]["id"] = json!("next draft");
    let late = live.request(season(), &later).unwrap();
    assert_eq!(late["status"], "waiting");
    assert_eq!(late["paths"], json!(["/round"]));
    let mut next = prep();
    next["view"]["self"]["strategy"] = json!("band_limit");
    next["confirm"] = same["confirm"].clone();
    let resolved = live.request(season(), &next).unwrap();
    assert_eq!(resolved["status"], "confirmed", "{resolved}");
    assert!(resolved["observation"]["self"]["shop"]["slots"].is_array());
    assert!(live.book.as_ref().unwrap().unread.is_empty());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_page_that_closed_by_itself_still_checks_the_covered_inventory() {
    let gd = season().modes.get("mode_single_20").unwrap();
    let skill = simcore_match::band_commands::skill_rows(&gd)
        .find(|s| s["effectId"].is_string())
        .unwrap();
    let bounty = &gd.choices()["cards"]["bounty"][0];
    for choice in [
        json!({"kind":"command","id":"draft","cards":[{"effectId":skill["effectId"]}]}),
        json!({"kind":"personal","id":"offer",
            "cards":[{"id":bounty["effectId"],"enemyKey":bounty["enemyKey"]}]}),
    ] {
        let mut live = Live::default();
        let mut req = prep();
        req["view"]["self"]["strategy"] = json!("band_limit");
        live.request(season(), &req).unwrap();
        let mut covered = req.clone();
        covered["view"].as_object_mut().unwrap().remove("self");
        covered["view"]["choice"] = choice;
        covered["verified"] = json!(["/choice"]);
        let page = live.request(season(), &covered).unwrap();
        assert_eq!(page["status"], "read", "{page}");
        live.book
            .as_mut()
            .unwrap()
            .unread
            .insert("/self/shop/slots".into());
        let page = live.request(season(), &covered).unwrap();
        assert!(page["observation"]["self"]["shop"]["slots"].is_null());
        // The unread stock may show anything. The balance was known all along.
        req["view"]["self"]["shop"]["slots"][0]["id"] = json!("chess_char_1_04_a");
        let mut wrong = req.clone();
        wrong["view"]["self"]["funds"] = json!(3);
        let reply = live.request(season(), &wrong).unwrap();
        assert_eq!(reply["status"], "conflict", "{reply}");
        assert_eq!(reply["paths"], json!(["/self/funds", "/choice"]));
        let reply = live.request(season(), &req).unwrap();
        assert_eq!(reply["paths"], json!(["/choice"]), "{reply}");
        req["verified"] = json!(["/choice"]);
        let open = live.request(season(), &req).unwrap();
        assert_eq!(open["status"], "read", "{open}");
        assert_eq!(open["observation"]["self"]["canArrange"], true);
        assert!(open["legal"].as_array().unwrap().contains(&json!(["end"])));
        assert!(live.book.as_ref().unwrap().unread.is_empty());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_benched_bond_keeps_an_unread_battle_gain_unknown_until_shown() {
    let mut live = Live::default();
    let mut req = prep();
    let unit = |uid: i32, id: &str| json!({"uid":uid,"kind":"chess","id":id,"items":[]});
    let on = |uid: i32, id: &str, col: i32| json!({"uid":uid,"kind":"chess","id":id,"items":[],"row":9,"col":col,"dir":"RIGHT"});
    let (cloud, frost) = ("chess_char_2_11_a", "chess_char_1_13_a");
    let me = &mut req["view"]["self"];
    me["hand"] = json!([]);
    me["board"] = json!([on(1, cloud, 3), on(2, frost, 4)]);
    me["bonds"] = json!([{"bondId":"skillfulShip","layers":89}]);
    live.request(season(), &req).unwrap();
    live.request(
        season(),
        &json!({"op":"live_battle","game_id":"test","seat":0,"round":1,"result":{"leaks":0}}),
    )
    .unwrap();
    req["view"]["round"] = json!(2);
    req["verified"] = json!(["/self/board", "/self/hand", "/self/shop/upgradePrice"]);
    let me = &mut req["view"]["self"];
    me["board"] = json!([]);
    me["hand"] = json!([unit(1, cloud), unit(2, frost)]);
    me["bonds"] = json!([]);
    let frame = live.request(season(), &req).unwrap();
    assert_eq!(frame["status"], "read", "{frame}");
    let unknown = frame["unknown"].as_array().unwrap();
    assert!(unknown.contains(&json!("/self/bonds/skillfulShip")));
    // Only bonds the battle could feed are in doubt.
    assert!(!unknown.contains(&json!("/self/bonds/miraShip")));
    req["verified"] = json!([]);
    req["confirm"] = json!({"decision_id":frame["decision_id"],
        "action":["deploy",1,9,3,"RIGHT"]});
    let me = &mut req["view"]["self"];
    me["board"] = json!([on(1, cloud, 3)]);
    me["hand"] = json!([unit(2, frost)]);
    me["bonds"] = json!([{"bondId":"skillfulShip","layers":95}]);
    let receipt = live.request(season(), &req).unwrap();
    assert_eq!(receipt["status"], "confirmed", "{receipt}");
    let export = json!({"op":"live_export","game_id":"test"});
    let snap = live.request(season(), &export).unwrap();
    let book: Value = serde_json::from_str(snap["snapshot"].as_str().unwrap()).unwrap();
    assert_eq!(book["player"]["layers"]["skillfulShip"], 95.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn activating_a_bond_with_unread_layers_settles_its_payout_from_the_screen() {
    // An inactive bond hides its layers. The purchase that activates it shows
    // them, and the catch-up payout must match the shown count, once.
    let mut live = Live::default();
    let mut req = prep();
    let me = &mut req["view"]["self"];
    me["hand"] = json!([{"uid":1,"kind":"chess","id":"chess_char_2_17_a","items":[]}]);
    me["shop"]["slots"] = json!([{"kind":"chess","id":"chess_char_3_16_a","price":3}]);
    live.request(season(), &req).unwrap();
    let export = json!({"op":"live_export","game_id":"test"});
    let snap = live.request(season(), &export).unwrap();
    let mut book: Value = serde_json::from_str(snap["snapshot"].as_str().unwrap()).unwrap();
    book["player"]["layers"]
        .as_object_mut()
        .unwrap()
        .remove("visiShip");
    book["unknown"]
        .as_array_mut()
        .unwrap()
        .push(json!("/self/bonds/visiShip"));
    let import = json!({"op":"live_import","game_id":"test","snapshot":book.to_string()});
    live.request(season(), &import).unwrap();
    let frame = live.request(season(), &req).unwrap();
    req["confirm"] = json!({"decision_id":frame["decision_id"],"action":["buy",0]});
    let me = &mut req["view"]["self"];
    me["hand"]
        .as_array_mut()
        .unwrap()
        .push(json!({"uid":91,"kind":"chess","id":"chess_char_3_16_a","items":[]}));
    me["shop"]["slots"] = json!([null]);
    me["bonds"] = json!([{"bondId":"visiShip","layers":15}]);
    me["funds"] = json!(3);
    let receipt = live.request(season(), &req).unwrap();
    assert_eq!(receipt["status"], "confirmed", "{receipt}");
    let snap = live.request(season(), &export).unwrap();
    let book: Value = serde_json::from_str(snap["snapshot"].as_str().unwrap()).unwrap();
    assert_eq!(book["player"]["counters"]["bondaddon:visi:paid"], 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn layer_rewards_already_reached_in_view_are_not_paid_again() {
    // The first observation can arrive after the refund threshold.
    let unit = |uid: u64, id: &str| json!({"uid":uid,"kind":"chess","id":id,"items":[]});
    let paid = |live: &mut Live| {
        let export = json!({"op":"live_export","game_id":"test"});
        let snap = live.request(season(), &export).unwrap();
        let book: Value = serde_json::from_str(snap["snapshot"].as_str().unwrap()).unwrap();
        let counter = &book["player"]["counters"]["bondaddon:visi:paid"];
        counter.as_f64().unwrap_or_default()
    };
    let mut live = Live::default();
    let mut req = prep();
    req["view"]["round"] = 12.into();
    let me = &mut req["view"]["self"];
    me["hand"] = json!([unit(1, "chess_char_2_17_a"), unit(2, "chess_char_3_16_a")]);
    me["funds"] = 10.into();
    me["bonds"] = json!([{"bondId":"visiShip","layers":15}]);
    me["shop"]["slots"] = json!([
        {"kind":"chess","id":"chess_char_1_02_a","price":2},
        {"kind":"chess","id":"chess_char_6_08_a","price":4}
    ]);
    let mut frame = live.request(season(), &req).unwrap();
    assert_eq!(paid(&mut live), 1.);
    // An ordinary purchase costs its price. Then Logos adds five layers, and the step
    // to 20 pays its two funds once.
    let buys = [
        ("chess_char_1_02_a", 15, 8, 1.),
        ("chess_char_6_08_a", 20, 6, 2.),
    ];
    for (i, (id, layers, funds, steps)) in buys.into_iter().enumerate() {
        req["confirm"] = json!({"decision_id":frame["decision_id"],"action":["buy",i]});
        let me = &mut req["view"]["self"];
        me["funds"] = funds.into();
        me["shop"]["slots"][i] = Value::Null;
        me["bonds"][0]["layers"] = layers.into();
        let hand = me["hand"].as_array_mut().unwrap();
        hand.push(unit(90 + i as u64, id));
        let receipt = live.request(season(), &req).unwrap();
        assert_eq!(receipt["status"], "confirmed", "{receipt}");
        req.as_object_mut().unwrap().remove("confirm");
        frame = live.request(season(), &req).unwrap();
        assert_eq!(paid(&mut live), steps);
    }
    req["verified"] = json!(["/self/bonds/visiShip", "/self/hand"]);
    req["view"]["self"]["bonds"][0]["layers"] = 31.into();
    assert_eq!(live.request(season(), &req).unwrap()["status"], "read");
    assert_eq!(paid(&mut live), 3.);
    let hand = &mut req["view"]["self"]["hand"];
    *hand = json!([unit(1, "chess_char_2_17_a")]);
    req["view"]["self"]["bonds"][0]["layers"] = 40.into();
    assert_eq!(live.request(season(), &req).unwrap()["status"], "read");
    assert_eq!(paid(&mut live), 3.);
    let mut live = Live::default();
    live.request(season(), &req).unwrap();
    assert_eq!(paid(&mut live), 4.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn card_keeps_unread_separate_from_ledger_unknown() {
    let mut live = Live::default();
    let mut req = prep();
    req["view"] = json!({"round":3,"map":"act3autochess_m02","choice":{
        "kind":"card","order":[0],"idx":0,"family":"item","taken":[],
        "cards":[{"kind":"item","id":"chess_item_1_01_e_a"}]}});
    live.request(season(), &req).unwrap();
    let book = live.book.as_mut().unwrap();
    book.unread.insert("/self/hand".into());
    let seen = live.request(season(), &req).unwrap();
    assert!(seen["observation"]["self"]["hand"].is_null());
    assert!(
        seen["unknown"]
            .as_array()
            .unwrap()
            .contains(&json!("/self/hand"))
    );
    let book = live.book.as_ref().unwrap();
    assert!(book.unread.contains("/self/hand"));
    assert!(!book.unknown.contains("/self/hand"));
}

#[path = "coop.rs"]
mod coop;

fn team_rest(round: i32, funds: i32, left: i32, board: Value, hand: Value) -> Value {
    let mut uid = 900;
    let mut piece = |row: &Value| {
        if row.is_null() {
            return Value::Null;
        }
        uid += 1;
        let mut piece = json!({"uid":uid,"kind":"chess","id":row[0],"items":row.get(3).unwrap_or(&json!([]))});
        if row[1].is_number() {
            piece["row"] = row[1].clone();
            piece["col"] = row[2].clone();
            piece["dir"] = json!("RIGHT");
        }
        piece
    };
    let board: Value = board.as_array().unwrap().iter().map(&mut piece).collect();
    let hand: Value = hand.as_array().unwrap().iter().map(|id| piece(&if id.is_null() { json!(null) } else { json!([id]) })).collect();
    json!({"op":"live_view","game_id":"test","mode":"mode_multi_abyss","seats":4,"seat":0,
    "view":{"round":round,"map":"act3autochess_m05","disabledBonds":[],
    "self":{"strategy":"band_bonus","lp":15,"funds":funds,"slotsLeft":left,"board":board,"hand":hand,
        "temp":[null,null,null,null,null],
        "shop":{"level":4,"upgradePrice":12,"frozen":false,"freeRefreshes":0,"refreshPrice":1,
            "slots":[null,null,{"kind":"chess","id":"chess_char_3_08_a","price":3},null,null,null],"offer":null}}}})
}

/// Sell the operator in the hand slot, before anything the sale brings is put on the page.
fn sell(live: &mut Live, page: &mut Value, slot: usize) {
    let frame = live.request(season(), page).unwrap();
    assert_eq!(frame["status"], "read", "{frame}");
    let sold = page["view"]["self"]["hand"][slot].take();
    page["view"]["self"]["funds"] = json!(1);
    page["confirm"] = json!({"decision_id":frame["decision_id"],"action":["sell",sold["uid"]]});
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_merged_ration_cannot_leave_the_worn_copy_on_the_page() {
    // Selling 伊桑 can bring 卡涅利安 and merge her ration with 黑键’s.
    let start = || {
        let page = team_rest(7, 0, 7, json!([
            ["chess_char_4_01_a",11,4,[{"id":"chess_item_3_04_e_a","uid":16}]]]),
            json!(["chess_char_3_18_a"]));
        let mut live = Live::default();
        let mut page = page;
        sell(&mut live, &mut page, 0);
        page["view"]["self"]["hand"][0] = json!({"uid":27,"kind":"chess","id":"chess_char_3_02_a","items":[]});
        (live, page)
    };
    let ration = |uid: u64, tier: &str| json!({"uid":uid,"kind":"item","id":format!("chess_item_3_04_e_{tier}")});

    let (mut live, mut page) = start();
    page["view"]["self"]["temp"][4] = ration(28, "b");
    let refused = live.request(season(), &page).unwrap();
    assert_eq!(refused["status"], "conflict", "{refused}");
    let paths = refused["paths"].as_array().unwrap();
    assert!(paths.contains(&json!("/self/board")), "{refused}");
    let board = refused["issues"].as_array().unwrap().iter().find(|x| x["path"] == "/self/board").unwrap();
    let cells = |side: &str, other: &str| {
        let other = board[other].as_array().unwrap();
        let rows = board[side].as_array().unwrap().iter().filter(|p| !other.contains(p));
        rows.map(|p| (p["row"].as_i64(), p["col"].as_i64())).collect::<Vec<_>>()
    };
    assert_eq!(cells("seen", "predicted"), [(Some(11), Some(4))]);
    assert_eq!(cells("predicted", "seen"), [(Some(11), Some(4))]);
    let mut twice = page.clone();
    twice["verified"] = refused["paths"].clone();
    assert_eq!(live.request(season(), &twice).unwrap()["status"], "confirmed");

    let (mut live, mut page) = start();
    page["view"]["self"]["temp"][4] = ration(28, "b");
    page["view"]["self"]["board"][0]["items"] = json!([]);
    let read = live.request(season(), &page).unwrap();
    assert_eq!(read["status"], "confirmed", "{read}");

    let (mut live, mut page) = start();
    page["view"]["self"]["temp"][4] = ration(28, "a");
    let refused = live.request(season(), &page).unwrap();
    assert_eq!(refused["paths"], json!(["/self/board", "/self/temp"]), "{refused}");
    let (mut live, mut page) = start();
    page["view"]["self"]["board"][0]["items"] = json!([]);
    let refused = live.request(season(), &page).unwrap();
    assert_eq!(refused["status"], "conflict", "{refused}");
    assert!(refused["paths"].as_array().unwrap().contains(&json!("/self/board")), "{refused}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_rest_that_starts_with_random_gear_conserves_it_too() {
    // The operator gives one random item as the rest starts.
    for (worn, gift, fits) in [(true, "b", false), (false, "b", true), (true, "", true)] {
        let mut live = Live::default();
        let mut page = prep();
        let me = &mut page["view"]["self"];
        me["hand"] = json!([]);
        me["board"] = json!([{"uid":1,"kind":"chess","id":"chess_char_6_07_a","row":10,"col":5,"dir":"RIGHT",
            "items":[{"uid":2,"id":"chess_item_1_01_e_a"}]}]);
        live.request(season(), &page).unwrap();
        let result = json!({"leaks":0,"layerGains":{},"unitsEnd":[],"tempLayerGains":{}});
        live.request(season(), &json!({"op":"live_battle","game_id":"test","seat":0,"round":1,"result":result}))
            .unwrap();
        page["view"]["round"] = json!(2);
        page["verified"] = json!(["/self/funds", "/self/shop/upgradePrice"]);
        let me = &mut page["view"]["self"];
        if !worn {
            me["board"][0]["items"] = json!([]);
        }
        let id = if gift.is_empty() { "chess_item_1_02_e_a".into() } else { format!("chess_item_1_01_e_{gift}") };
        me["temp"] = json!([{"uid":3,"kind":"item","id":id}]);
        let read = live.request(season(), &page).unwrap();
        assert_eq!(read["status"], if fits { "read" } else { "conflict" }, "{read}");
        if !fits {
            assert!(read["paths"].as_array().unwrap().contains(&json!("/self/board")), "{read}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_random_promotion_requires_readback() {
    // A sale that brings a third 陨星 opens a promotion page.
    for level in 4..=6 {
        let mut page = team_rest(9, 0, 7, json!([["chess_char_1_17_a",11,6]]),
            json!(["chess_char_1_17_a","chess_char_3_18_a"]));
        page["view"]["self"]["shop"]["level"] = json!(level);
        let mut live = Live::default();
        sell(&mut live, &mut page, 1);
        let project = json!({"op":"live_project","game_id":"test","seat":0,
            "decision_id":page["confirm"]["decision_id"],"action":page["confirm"]["action"]});
        let projection = live.request(season(), &project).unwrap();
        let readback = projection["readback"].as_array().unwrap();
        assert!(readback.contains(&json!("/self/shop/offer")), "{readback:?}");

        let me = &mut page["view"]["self"];
        me["hand"][0] = Value::Null;
        me["board"][0]["id"] = json!("chess_char_1_17_b");
        me["board"][0]["uid"] = json!(43);
        let cards = ["chess_char_5_02_a", "chess_char_5_17_a", "chess_char_5_21_a"];
        let cards = cards.map(|id| json!({"kind":"chess","id":id,"price":0}));
        me["shop"] = json!({"level":level,"upgradePrice":12,"frozen":null,"freeRefreshes":null,"refreshPrice":null,
            "slots":[],"offer":{"slots":cards}});
        let read = live.request(season(), &page).unwrap();
        assert_eq!(read["status"], "confirmed", "{read}");
        let shown = read["observation"]["self"]["shop"]["offer"]["slots"].as_array().unwrap();
        assert!(shown.iter().map(|card| &card["id"]).eq(cards.iter().map(|card| &card["id"])), "{shown:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_battle_leaves_the_layers_of_an_inactive_bond_known() {
    // Two 乌萨斯 operators leave the bond inactive.
    let bond = "/self/bonds/ursusShip";
    for (last, open) in [(json!(["chess_char_1_15_a",12,4]), false), (json!(["chess_char_1_16_a",9,4]), true)] {
        let page = team_rest(4, 0, 5, json!([
            ["chess_char_2_20_a",11,5], ["chess_char_3_03_a",9,3], last]), json!([]));
        let mut live = Live::default();
        let mut shown = page.clone();
        shown["view"]["self"]["bonds"] = json!([{"bondId":"ursusShip","layers":0}]);
        let frame = live.request(season(), &shown).unwrap();
        let rows = frame["observation"]["self"]["bonds"].as_array().unwrap();
        let row = rows.iter().find(|b| b["bondId"] == "ursusShip").unwrap();
        assert_eq!(row["active"], open, "{row}");
        let report = live.request(season(), &json!({"op":"live_battle","game_id":"test","seat":0,"round":4,
            "result":{"leaks":0}})).unwrap();
        assert_eq!(report["unknown"].as_array().unwrap().contains(&json!(bond)), open, "{report}");
    }
}
