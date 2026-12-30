// Settlement and 联防 carry-over of 临时层数.
use super::*;

/// One player with the given chess on the board (row 9, columns 2..) and `layers` fixed 【乌萨斯】 layers.
fn game(gd: Arc<GameData>, board_chess: &[&str], layers: f64) -> Match {
    let seat: Seat = serde_json::from_value(json!({"playerId": "p", "seat": 0})).unwrap();
    let mut m = Match::new(gd, MatchOptions { seed: 6 }, vec![seat]).unwrap();
    assert!(
        m.bond_playable("ursusShip"),
        "fixture needs an enabled Ursus bond"
    );
    for (i, id) in board_chess.iter().enumerate() {
        let piece = m.state.new_piece(PieceKind::Chess, *id);
        m.players[0]
            .board
            .push((board::tile_key((9, 2 + i as i32)), piece));
    }
    m.players[0].layers.insert("ursusShip".into(), layers);
    m.recompute_player(0);
    m
}

fn settle_with(m: &mut Match, result: Value) {
    m.state.last_results = vec![("p".into(), result)];
    m.settle(None, None);
}

// 折桠 garrison_184_a (SERVER_CONVERT_TEMP_BOND, count 2) turns 2 temporary 【乌萨斯】 layers into fixed ones: of
// the 5 temporary layers a battle ended with, 2 become fixed and the other 3 are gone.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn temp_layer_class_settlement_converts_then_drops_the_rest() {
    let gd = season();
    // 折桠, 烈夏, 真理: three 【乌萨斯】 on the board, so the bond is active.
    let mut m = game(
        gd.clone(),
        &[
            "chess_char_1_01_a",
            "chess_char_1_16_a",
            "chess_char_2_20_a",
        ],
        10.,
    );
    assert!(m.players[0].bonds["ursusShip"].active);
    settle_with(&mut m, json!({"tempLayerGains": {"ursusShip": 5}}));
    assert_eq!(m.players[0].layers["ursusShip"], 12.);
    assert!(m.players[0].deferred.get("tempLayers").is_none());
    assert!(m.players[0].pending_temp_layers.is_none());
    // Without the converting garrison nothing is kept.
    let mut m = game(
        gd,
        &[
            "chess_char_1_16_a",
            "chess_char_2_20_a",
            "chess_char_3_25_a",
        ],
        10.,
    );
    settle_with(&mut m, json!({"tempLayerGains": {"ursusShip": 5}}));
    assert_eq!(m.players[0].layers["ursusShip"], 10.);
}

// 乌啾 garrison_21_a converts 1 layer per 【乌萨斯】 on the board: three convert 3, capped by what is held.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn temp_layer_class_settlement_per_member_conversion_is_capped_by_the_temp_layers() {
    let gd = season();
    let board = [
        "chess_char_3_03_a",
        "chess_char_1_16_a",
        "chess_char_2_20_a",
    ];
    let mut m = game(gd.clone(), &board, 10.);
    settle_with(&mut m, json!({"tempLayerGains": {"ursusShip": 5}}));
    assert_eq!(m.players[0].layers["ursusShip"], 13.);
    let mut m = game(gd, &board, 10.);
    settle_with(&mut m, json!({"tempLayerGains": {"ursusShip": 2}}));
    assert_eq!(m.players[0].layers["ursusShip"], 12.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leader_battles_convert_temporary_layers() {
    for (converter, expected) in [("chess_char_1_01_a", 12.), ("chess_char_3_03_a", 13.)] {
        let board = [converter, "chess_char_1_16_a", "chess_char_2_20_a"];
        let mut m = game(season(), &board, 10.);
        m.settle_boss_seat(0, &json!({"tempLayerGains": {"ursusShip": 5}}), true);
        assert_eq!(m.players[0].layers["ursusShip"], expected, "{converter}");
        assert!(m.players[0].deferred.get("tempLayers").is_none());
    }
}

// Carry the elapsed percentage of the redeployment timer into joint defence.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn joint_defence_takes_over_health_and_redeployment_progress() {
    let mut m = game(season(), &["chess_char_1_16_a", "chess_char_2_20_a"], 0.);
    m.state.round = 5;
    let [down, up] = [0, 1].map(|i| m.players[0].board[i].1.uid);
    m.state.last_results = vec![(
        "p".into(),
        json!({"unitsEnd":[
            {"uid":down,"alive":false,"hpPct":0,"sp":3,"respawnProgress":0.834},
            {"uid":up,"alive":true,"hpPct":0.001,"sp":4},
        ]}),
    )];
    let plan = crate::unite::UnitePlan {
        helpers: vec!["p".into()],
        leakers: vec![],
        leaked: vec![],
        not_reentered: Default::default(),
    };
    let field = m.unite_opts(&plan);
    let carried = |uid: u64| {
        let units = crate::array(&field.players()[0]["units"]);
        units.iter().find(|u| u["uid"] == uid).unwrap()["carryState"].clone()
    };
    assert_eq!(carried(down), json!({"down":true,"respawnProgress":0.83}));
    assert_eq!(carried(up), json!({"hpPct":0.01,"sp":4.}));
}

// Joint defence starts with the temporary layers left at
// the end of the player's own battle. They remain
// available until joint defence ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn temp_layer_class_unite_input_carries_the_own_battle_temp_layers() {
    let gd = season();
    let mut m = game(
        gd,
        &[
            "chess_char_1_16_a",
            "chess_char_2_20_a",
            "chess_char_3_25_a",
        ],
        10.,
    );
    let normal = m.battle_input(0, "L", 0, &Default::default(), false);
    assert!(normal["bonds"]["ursusShip"].get("tempLayers").is_none());
    m.players[0].pending_temp_layers = Some([("ursusShip".to_string(), 6.)].into());
    let unite = m.battle_input(0, "L", 0, &Default::default(), true);
    assert_eq!(unite["bonds"]["ursusShip"]["tempLayers"], json!(6.0));
    let layers = simcore_model::effect_content::BondLayers::new(&unite["bonds"], false);
    assert_eq!(layers.live("ursusShip"), 16.);
    let mut frozen = layers;
    assert_eq!(frozen.add_temp("ursusShip", 2.), 0., "no gains in 联防");
}
