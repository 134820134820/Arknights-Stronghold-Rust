// The battle input carries the hand's full loadouts whenever a trait or bond can bring a hand piece in.
use super::{chess, game, put_board, season};
use crate::player_state::PieceKind;
use serde_json::{Value, json};

fn bench(board: &[&str], items: &[&str]) -> Value {
    let mut m = game(season());
    let mut piece = chess(&mut m, "chess_char_3_19_a"); // 坚守、助力
    piece.items = Some(
        items
            .iter()
            .map(|id| m.state.new_piece(PieceKind::Item, *id))
            .collect(),
    );
    m.players[0].hand[2] = Some(piece);
    put_board(&mut m, board);
    m.battle_input(0, "L", 0, &Default::default(), false)["bench"].take()
}

const SWITCHER: &str = "chess_char_3_20_a"; // 历阵锐枪芬
const KAZIMIERZ: [&str; 6] = [
    "chess_char_1_04_a",
    "chess_char_2_06_a",
    "chess_char_3_12_a",
    "chess_char_4_13_a",
    "chess_char_5_24_a",
    "chess_char_5_11_a",
];

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_bench_piece_carries_the_bonds_its_equipment_grants() {
    const FLAG: &str = "chess_item_4_04_e_a"; // 卡西米尔竞技旗
    const MORPH: &str = "chess_item_6_03_e_a"; // 变形同构体
    assert_eq!(
        bench(&[SWITCHER], &[FLAG])[0]["bonds"],
        json!(["steadShip", "deputShip"])
    );
    assert_eq!(
        bench(&[SWITCHER], &[MORPH, FLAG])[0]["bonds"],
        json!(["steadShip", "deputShip", "kazimierzShip"])
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn six_kazimierz_operators_send_the_hand_into_battle_input() {
    assert_eq!(bench(&KAZIMIERZ[..5], &[]), Value::Null);
    let rows = bench(&KAZIMIERZ, &[]);
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["idx"], 2);
    assert!(rows[0]["uid"].is_u64() && !rows[0]["skillIndex"].is_null());
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shu_on_the_board_or_in_the_hand_sends_the_hand_into_battle_input() {
    let mut m = game(season());
    m.players[0].hand[2] = Some(chess(&mut m, "chess_char_1_03_a"));
    put_board(&mut m, &["chess_char_5_05_a"]); // 黍
    let input = m.battle_input(0, "L", 0, &Default::default(), false);
    assert_eq!(input["bench"][0]["idx"], 2);

    let mut m = game(season());
    m.players[0].hand[3] = Some(chess(&mut m, "chess_char_5_05_a"));
    put_board(&mut m, &["chess_char_1_03_a"]);
    let input = m.battle_input(0, "L", 0, &Default::default(), false);
    assert_eq!(input["bench"][0]["idx"], 3);

    let mut m = game(season());
    m.players[0].hand[2] = Some(chess(&mut m, "chess_char_1_03_a"));
    put_board(&mut m, &["chess_char_1_03_a"]);
    let input = m.battle_input(0, "L", 0, &Default::default(), false);
    assert!(input.get("bench").is_none(), "{}", input["bench"]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_deck_talent_in_the_hand_sends_the_hand_into_battle_input() {
    let mut m = game(season());
    m.players[0].hand[4] = Some(chess(&mut m, "chess_char_3_11_a")); // 斯卡蒂
    put_board(&mut m, &["chess_char_1_03_a"]);
    let input = m.battle_input(0, "L", 0, &Default::default(), false);
    assert_eq!(input["bench"][0]["idx"], 4);
}
