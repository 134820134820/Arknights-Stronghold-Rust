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
    // Without an earlier view, either twin may own it. One whose range covers it comes first.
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
    // Null stands for a seat that already picked, never for a later turn. Every earlier seat still needs its
    // strategy.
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
fn every_early_decision_reads_back_like_the_simulation() {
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
            let read = Live::default()
                .request(season(), &req)
                .unwrap_or_else(|e| panic!("{mode} seed {seed} {:?}: {e}", d.kind));
            assert_eq!(
                read["legal"], source["legal"],
                "{mode} seed {seed} {:?}",
                d.kind
            );
            assert_eq!(
                read["observation"]["choice"], source["observation"]["choice"],
                "{mode} seed {seed} {:?}",
                d.kind
            );
            if d.kind == DecisionKind::Prep {
                for key in source["observation"]["self"].as_object().unwrap().keys() {
                    if matches!(
                        key.as_str(),
                        "itemIncome" | "pendingFunds" | "roundGained" | "perfectStreak"
                    ) {
                        assert!(read["observation"]["self"][key].is_null());
                        continue;
                    }
                    assert_eq!(
                        read["observation"]["self"][key], source["observation"]["self"][key],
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
fn personal_and_command_choices_are_not_inventory_menus() {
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
fn hp_exchange_requires_a_known_lower_living_ally() {
    let mut req = prep();
    req["mode"] = json!("mode_multi_normal");
    req["seats"] = 2.into();
    req["view"]["round"] = 4.into();
    let me = &mut req["view"]["self"];
    me["lp"] = 1.into();
    me["command"] =
        json!({"effectId":"aceffect_band_94","currentCost":0,"usable":true,"targets":[{}]});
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
fn projection_does_not_consume_the_view() {
    let mut live = Live::default();
    let view = prep();
    let id = live.request(season(), &view).unwrap()["decision_id"].clone();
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
fn an_unsupported_turn_becomes_two_moves_or_no_route() {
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
fn an_operator_is_identified_by_level_and_tier() {
    let mut live = Live::default();
    let mut req = json!({"op":"live_detail","mode":"mode_single_20","id":"chess_char_1_01_a","level":50,"tier":1});
    let got = live.request(season(), &req).unwrap();
    assert_eq!(got["id"], "chess_char_1_01_b");
    req["tier"] = 2.into();
    assert!(live.request(season(), &req).is_err());
}

#[path = "paired.rs"]
mod paired;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn contradictory_or_unchanged_confirmed_do_not_spend_the_decision() {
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
    let reply = live.request(season(), &req).unwrap();
    assert_eq!(reply["status"], "confirmed");
    let card = &reply["observation"]["self"]["shop"]["slots"][0];
    assert_eq!(card["id"], "chess_char_1_02_a");
    assert_eq!(card["sold"], true);
    assert!(
        !reply["legal"]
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
fn a_training_target_may_be_listed_among_the_ordinary_enemies() {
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
fn a_solo_seat_cannot_claim_a_boss_partner() {
    let mut req = prep();
    req["view"]["enemyKinds"] = json!(["enemy_1007_slime"]);
    req["view"]["paired"] = json!(false);
    assert_eq!(
        Live::default().request(season(), &req).unwrap()["status"],
        "read"
    );
    req["view"]["paired"] = json!(true);
    assert!(Live::default().request(season(), &req).is_err());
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
fn verified_command_counters_correct_the_book() {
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
fn a_random_gain_keeps_the_hidden_state_of_the_operator_in_view() {
    // The equipment draws one operator of the first bond. Only the one in view may leave its counter in the book.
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
        let reply = live.request(season(), &req).unwrap();
        assert_eq!(reply["status"], "confirmed", "{gain}: {reply}");
        assert!(
            !reply["unknown"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p.as_str().unwrap().starts_with("/hidden")),
            "{gain}: {}",
            reply["unknown"]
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

/// The page timed out before a choice. The covered inventory is still checked, and preparation goes on.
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
    // The next round opens with both members benched, so no count is in view.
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
    let reply = live.request(season(), &req).unwrap();
    assert_eq!(reply["status"], "confirmed", "{reply}");
    let export = json!({"op":"live_export","game_id":"test"});
    let snap = live.request(season(), &export).unwrap();
    let book: Value = serde_json::from_str(snap["snapshot"].as_str().unwrap()).unwrap();
    assert_eq!(book["player"]["layers"]["skillfulShip"], 95.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn activating_a_bond_with_unread_layers_settles_its_payout_from_the_view() {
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
    let reply = live.request(season(), &req).unwrap();
    assert_eq!(reply["status"], "confirmed", "{reply}");
    let snap = live.request(season(), &export).unwrap();
    let book: Value = serde_json::from_str(snap["snapshot"].as_str().unwrap()).unwrap();
    assert_eq!(book["player"]["counters"]["bondaddon:visi:paid"], 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn layer_rewards_already_reached_in_view_are_not_paid_again() {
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
        let reply = live.request(season(), &req).unwrap();
        assert_eq!(reply["status"], "confirmed", "{reply}");
        req.as_object_mut().unwrap().remove("confirm");
        frame = live.request(season(), &req).unwrap();
        assert_eq!(paid(&mut live), steps);
    }
    // Layers that grew unseen, as in a battle, have been paid too.
    req["verified"] = json!(["/self/bonds/visiShip", "/self/hand"]);
    req["view"]["self"]["bonds"][0]["layers"] = 31.into();
    assert_eq!(live.request(season(), &req).unwrap()["status"], "read");
    assert_eq!(paid(&mut live), 3.);
    // An inactive bond cannot pay. Only the first view takes its steps as paid.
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
