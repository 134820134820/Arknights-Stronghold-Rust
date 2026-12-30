// Issue #3, solo 20. The communicator resolves each reward against the remaining stock.
use super::*;
use crate::{match_state::Phase, player::acquire::ItemGain};

const PHONE: &str = "chess_item_2_06_e_a";
const GOLD_PHONE: &str = "chess_item_2_06_e_b";
const LORD: &str = "chess_char_6_12_a"; // 魔王
const MIRROR: &str = "chess_char_1_20_a"; // 镜匠
const IRONHIDE: &str = "chess_char_5_22_a"; // 暴躁铁皮（大丑）

fn solo(level: i32) -> Match {
    let mut m = game(release().modes.get("mode_single_20").unwrap());
    m.set_disabled_bonds(vec![]);
    m.state.phase = Phase::Prep;
    m.state.round = 5;
    m.players[0].shop.level = level;
    m
}

fn call(m: &mut Match, host: u64, phone: &str, expected: &[&str]) -> Vec<u64> {
    let item = m.acquire_item(0, phone, ItemGain::default()).unwrap();
    m.equip(0, item, host, None).unwrap();
    assert!(m.players[0].find(item).is_none());
    let mut gained = m.players[0].all_chess();
    gained.retain(|p| p.uid > item);
    gained.sort_by_key(|p| p.uid);
    assert_eq!(
        gained.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        expected
    );
    gained.iter().map(|p| p.uid).collect()
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn above_shop_level_takes_a_copy_and_selling_returns_it() {
    let mut m = solo(5);
    let host = m.grant_chess(0, LORD, "test", false, true).unwrap();
    let left = m.pool.left(LORD);
    let copy = call(&mut m, host, PHONE, &[LORD])[0];
    assert_eq!(m.pool.left(LORD), left - 1);
    m.sell(0, copy).unwrap();
    assert_eq!(m.pool.left(LORD), left);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gold_phone_can_complete_a_merge_above_shop_level() {
    let mut m = solo(5);
    let host = m.grant_chess(0, LORD, "test", false, true).unwrap();
    let elite = call(&mut m, host, GOLD_PHONE, &["chess_char_6_12_b"])[0];
    assert!(m.players[0].find(host).is_none());
    assert_eq!(m.pool.left(LORD), m.pool.cap(LORD) - 3);
    m.sell(0, elite).unwrap();
    assert_eq!(m.pool.left(LORD), m.pool.cap(LORD));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn empty_pool_gives_a_normal_thirteenth_copy_from_an_elite() {
    let mut m = solo(2);
    assert_eq!(m.pool.cap(MIRROR), 12);
    let elites = [(); 4].map(|_| m.grant_chess(0, MIRROR, "test", true, true).unwrap());
    assert_eq!(m.pool.left(MIRROR), 0);
    let copy = call(&mut m, elites[0], PHONE, &[MIRROR])[0];
    assert_eq!(m.pool.left(MIRROR), 0);

    // Use the existing overdraw accounting until in-game resale behavior is verified.
    m.sell(0, elites[0]).unwrap();
    assert_eq!(m.pool.left(MIRROR), 2);
    m.sell(0, copy).unwrap();
    assert_eq!(m.pool.left(MIRROR), 3);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ironhide_gets_the_last_mirror_then_itself() {
    let mut m = solo(2);
    let host = m.grant_chess(0, IRONHIDE, "test", false, false).unwrap();
    m.pool.take(MIRROR, m.pool.left(MIRROR), false);
    call(&mut m.clone(), host, PHONE, &[IRONHIDE]);
    m.pool.give(MIRROR, 1);
    call(&mut m, host, GOLD_PHONE, &[MIRROR, IRONHIDE]);
    assert_eq!(m.pool.left(MIRROR), 0);
    assert!(!m.pool.has(IRONHIDE));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn only_active_diy_slots_can_supply_their_own_operator() {
    const SLOT: &str = "chess_char_5_diy1_a";
    for brought in [true, false] {
        let mut m = solo(2);
        m.players[0]
            .try_set_diy(&m.gd, &json!({SLOT:{"charId":"char_601_cguard"}}))
            .unwrap();
        m.players[0].diy_bring = Some(if brought { vec![SLOT.into()] } else { vec![] });
        m.set_disabled_bonds(vec![]);
        m.pool.take(MIRROR, m.pool.left(MIRROR), false);
        put_board(&mut m, &[SLOT]);
        let host = m.players[0].board[0].1.uid;
        let left = m.players[0].diy_stock.left(SLOT);
        if brought {
            call(&mut m, host, PHONE, &[SLOT]);
            assert_eq!(m.players[0].diy_stock.left(SLOT), left - 1);
        } else {
            call(&mut m, host, PHONE, &[]);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn no_fallback_for_banned_or_unmarked_hidden_holders() {
    for id in [LORD, "chess_char_3_22_a"] {
        let mut m = solo(5);
        if id == LORD {
            m.set_disabled_bonds(vec!["maniShip".into()]);
        }
        assert!(!m.pool.has(id));
        put_board(&mut m, &[id]);
        let host = m.players[0].board[0].1.uid;
        call(&mut m, host, PHONE, &[]);
    }
}
