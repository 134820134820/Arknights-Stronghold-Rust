// 消解空间 marks an operator; who takes over is decided in battle, from the hand as it is then.
use super::{chess, game, put_board, season};
use serde_json::json;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_dissolution_mark_sends_the_whole_hand_and_picks_nobody() {
    let mut m = game(season());
    put_board(&mut m, &["chess_char_1_03_a"]);
    let uid = m.battle_input(0, "L", 0, &Default::default(), false)["units"][0]["uid"].clone();
    m.players[0].hand[1] = Some(chess(&mut m, "chess_char_1_04_a"));
    m.players[0].hand[3] = Some(chess(&mut m, "chess_char_2_08_a"));
    m.players[0].band_id = Some("band_91".into());
    m.players[0].command = json!({"currentEffectId":"aceffect_band_91"});
    assert!(m.battle_input(0, "L", 0, &Default::default(), false)["bench"].is_null());
    m.players[0].command_marks.push(json!({"id":1,"uid":uid,"tag":"eff_band22","round":m.state.round}));
    let input = m.battle_input(0, "L", 0, &Default::default(), false);
    assert_eq!(input["commandMarks"].as_array().unwrap().len(), 1, "{input}");
    let slots: Vec<_> = input["bench"].as_array().unwrap().iter().map(|p| p["idx"].as_u64().unwrap()).collect();
    assert_eq!(slots, [1, 3]);
    assert!(input.get("commandReserves").is_none());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn focus_upgrades_the_fifth_elite_only_in_battle_input() {
    let mut m = game(season());
    put_board(&mut m, &[
        "chess_char_1_01_b", "chess_char_1_03_b", "chess_char_1_04_b",
        "chess_char_1_05_b", "chess_char_1_07_a",
    ]);
    let uid = m.players[0].board[4].1.uid;
    m.players[0].band_id = Some("band_evolve".into());
    m.players[0].command = json!({"currentEffectId":"aceffect_band_102"});
    m.players[0].command_marks.push(json!({"id":1,"uid":uid,"tag":"eff_band14","round":m.state.round}));
    let input = m.battle_input(0, "L", 0, &Default::default(), false);
    assert_eq!(input["bonds"]["suntShip"]["count"], 4);
    let units = input["units"].as_array().unwrap();
    assert_eq!(units.iter().find(|u| u["uid"] == uid).unwrap()["chessId"], "chess_char_1_07_b");
    assert_eq!(m.players[0].board[4].1.id, "chess_char_1_07_a");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn alone_in_hand_sends_her_card_to_battle() {
    let mut m = game(season());
    put_board(&mut m, &["chess_char_1_04_a"]);
    m.players[0].hand[2] = Some(chess(&mut m, "chess_char_5_21_a"));
    let input = m.battle_input(0, "L", 0, &Default::default(), false);
    assert_eq!(input["bench"][0]["chessId"], "chess_char_5_21_a");
    assert_eq!(input["bench"][0]["idx"], 2);
}
