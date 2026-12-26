//! `self.lineupReads` moves when, and only when, the game looked at who stands on the board.
use super::*;
use crate::{decision::after_action, match_state::Phase};

/// A preparation with 复奏 and 伊桑 on the bench and, if asked, 莱塔尼亚 active on the board.
fn prepared(active: bool) -> (Match, u64) {
    let gd = season();
    let mut m = game(gd.clone());
    m.state.phase = Phase::Prep;
    m.state.round = 5;
    m.start_player_round(0, 5);
    if active {
        let ids: Vec<_> = crate::entries(&gd.raw()["chess"])
            .filter(|(id, r)| {
                !gd.is_golden(id)
                    && *id != "chess_char_2_07_a"
                    && crate::array(&r["bonds"]).contains(&json!("lethaniaShip"))
            })
            .map(|(id, _)| id.as_str())
            .take(3)
            .collect();
        put_board(&mut m, &ids);
        assert!(m.players[0].bonds["lethaniaShip"].active);
    }
    for (i, id) in [
        "chess_char_2_07_a",
        "chess_char_3_18_a",
        "chess_char_1_05_a",
    ]
    .iter()
    .enumerate()
    {
        let piece = chess(&mut m, id);
        m.players[0].hand[i] = Some(piece);
    }
    let ethan = m.players[0].hand[1].as_ref().unwrap().uid;
    m.start_preparation(0);
    m.players[0].funds = 100.;
    assert_eq!(reads(&m), 0);
    (m, ethan)
}

fn reads(m: &Match) -> i64 {
    after_action(m, 0).unwrap()["self"]["lineupReads"]
        .as_i64()
        .unwrap()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lineup_reads_follow_the_effects_that_look_at_the_board() {
    for active in [false, true] {
        let (mut m, ethan) = prepared(active);
        let mut act = |action: Value| {
            let before = reads(&m);
            m.step_preparation(0, &action).unwrap();
            reads(&m) > before
        };
        // The first paid refresh looks for an active 莱塔尼亚 whether or not it finds one.
        assert!(!act(json!(["freeze"])));
        assert!(act(json!(["refresh"])), "active {active}");
        assert!(!act(json!(["refresh"])), "active {active}");
        assert!(!act(json!(["buy", 0])), "active {active}");
        // 伊桑 counts heads when sold. A sale alone does not.
        assert!(act(json!(["sell", ethan])), "active {active}");
        let plain = m.players[0].hand[2].as_ref().unwrap().uid;
        m.step_preparation(0, &json!(["sell", plain])).unwrap();
        let before = reads(&m);
        m.emit_effect(0, "onPrepEnd", json!({"round":5}));
        assert_eq!(reads(&m), before, "the end of a preparation does not count");
        m.state.round = 6;
        m.start_player_round(0, 6);
        m.start_preparation(0);
        assert_eq!(reads(&m), 0);
    }
}

// 维多利亚 pays a layer step on activation: owing one and collecting one both look at the board.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lineup_reads_cover_gear_owed_and_collected() {
    let mut m = prepared(false).0;
    m.add_layers(0, "victoriaShip", 20., false, "test");
    assert_eq!(reads(&m), 0);
    m.add_layers(0, "victoriaShip", 10., false, "test");
    let owed = reads(&m);
    assert!(owed > 0);
    put_board(
        &mut m,
        &[
            "chess_char_1_05_a",
            "chess_char_4_14_a",
            "chess_char_6_07_a",
        ],
    );
    assert!(m.players[0].bonds["victoriaShip"].active);
    m.emit_effect(0, "onActiveBonds", json!({}));
    let paid = reads(&m);
    assert!(paid > owed);
    m.emit_effect(0, "onActiveBonds", json!({}));
    assert_eq!(reads(&m), paid);
}
