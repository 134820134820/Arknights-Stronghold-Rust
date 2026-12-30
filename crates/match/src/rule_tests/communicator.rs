use super::{Match, PieceKind, game, release};
use crate::{match_state::Phase, pool::SharedPool};

const KING: &str = "chess_char_6_12_a";
const MIRROR: &str = "chess_char_1_20_a";
const ELITE: &str = "chess_char_1_20_b";
const IRON: &str = "chess_char_5_22_a";

fn prep(level: i32) -> Match {
    let mut m = game(release().modes.get("mode_single_20").unwrap());
    m.state.phase = Phase::Prep;
    m.state.bond_choice = None;
    m.state.disabled_bonds.clear();
    m.state.static_inactive_bonds.clear();
    m.state.banned_chess.clear();
    m.pool = SharedPool::new(m.gd.clone(), &[]);
    m.players[0].shop.level = level;
    m
}

fn call(m: &mut Match, target: u64, advanced: bool) {
    let id = if advanced {
        "chess_item_2_06_e_b"
    } else {
        "chess_item_2_06_e_a"
    };
    let phone = m.state.new_piece(PieceKind::Item, id);
    let uid = phone.uid;
    m.players[0].stow(phone, true, Default::default()).unwrap();
    m.equip(0, uid, target, None).unwrap();
    assert!(m.players[0].find(uid).is_none());
}

fn count(m: &Match, id: &str) -> usize {
    m.players[0]
        .all_chess()
        .iter()
        .filter(|p| p.id == id)
        .count()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn carrier_above_shop_level_still_uses_available_stock() {
    let mut m = prep(5);
    let uid = m.acquire_chess(0, KING, true, "test").unwrap();
    let left = m.pool.left(KING);
    call(&mut m, uid, false);
    assert_eq!(count(&m, KING), 2);
    assert_eq!(m.pool.left(KING), left - 1);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn exhausted_elite_carrier_grants_a_normal_copy() {
    let mut m = prep(2);
    let uid = m.acquire_chess(0, ELITE, true, "test").unwrap();
    for _ in 0..3 {
        m.acquire_chess(0, ELITE, true, "test").unwrap();
    }
    assert_eq!(m.pool.left(MIRROR), 0);
    call(&mut m, uid, false);
    assert_eq!(count(&m, ELITE), 4);
    assert_eq!(count(&m, MIRROR), 1);
    let extra = m.players[0]
        .all_chess()
        .into_iter()
        .find(|p| p.id == MIRROR)
        .unwrap();
    let id = extra.uid;
    m.sell(0, id).unwrap();
    assert_eq!(m.pool.left(MIRROR), 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn advanced_communicator_checks_other_candidates_for_each_draw() {
    let mut m = prep(2);
    let uid = m.acquire_chess(0, IRON, false, "test").unwrap();
    for id in [ELITE, ELITE, ELITE, MIRROR, MIRROR] {
        m.acquire_chess(0, id, true, "test").unwrap();
    }
    assert_eq!(m.pool.left(MIRROR), 1);
    call(&mut m, uid, true);
    assert_eq!(count(&m, ELITE), 4);
    assert_eq!(count(&m, IRON), 2);
}
