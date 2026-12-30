// The shop's equipment slot draws one of the copies left, whichever tier it is of.
use super::*;
use crate::player::acquire::ItemGain;

const PHONE: &str = "chess_item_2_06_e_a"; // 简易通讯机, five copies

fn weight(m: &Match, id: &str, level: i32) -> f64 {
    let stock = m.owned_stock();
    let owned: Vec<_> = stock.iter().collect();
    m.item_pool
        .shop_weights(level, &owned)
        .iter()
        .find(|(key, _)| *key == id)
        .map_or(0., |(_, w)| *w)
}

fn tier_weights(m: &Match, level: i32) -> Vec<f64> {
    let mut tiers = vec![0.; level as usize];
    for (id, w) in m.item_pool.shop_weights(level, &[]) {
        tiers[m.gd.item(id).unwrap()["tier"].as_i64().unwrap() as usize - 1] += w;
    }
    tiers
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn equipment_tiers_weigh_as_many_copies_as_they_have() {
    let mut m = game(season());
    assert_eq!(tier_weights(&m, 1), [28.]);
    assert_eq!(tier_weights(&m, 4), [28., 53., 95., 95.]);

    // Bans take operators out of the shop and leave its equipment as it is.
    m.state.disabled_bonds = m.gd.bond_ids.clone();
    assert_eq!(tier_weights(&m, 4), [28., 53., 95., 95.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn special_hammers_are_granted_but_never_sold() {
    let mut m = game(season());
    assert_eq!(tier_weights(&m, 5), [28., 53., 95., 95., 68.]);
    for id in ["2_03", "3_08", "3_09", "4_05", "5_07"] {
        let id = format!("chess_item_{id}_e_a");
        assert_eq!(weight(&m, &id, 6), 0., "{id}");
        assert!(m.acquire_item(0, &id, ItemGain::default()).is_some(), "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn owned_equipment_leaves_the_shop_stock() {
    let mut m = game(season());
    assert_eq!(weight(&m, PHONE, 4), 5.);
    let loose = m.state.new_piece(PieceKind::Item, PHONE);
    m.players[0].hand[0] = Some(loose);
    assert_eq!(weight(&m, PHONE, 4), 4.);
    // An elite one is made of two.
    let elite = m.state.new_piece(PieceKind::Item, "chess_item_2_06_e_b");
    m.players[0].hand[1] = Some(elite);
    assert_eq!(weight(&m, PHONE, 4), 2.);
    let elite = m.state.new_piece(PieceKind::Item, "chess_item_2_06_e_b");
    m.players[0].hand[2] = Some(elite);
    assert_eq!(weight(&m, PHONE, 4), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn displayed_overdraw_recovers_only_after_holdings_fall_below_the_cap() {
    let mut m = game(season());
    let gain = |m: &mut Match, displayed| {
        m.acquire_item(0, PHONE, ItemGain { displayed, defer_merge: true, ..Default::default() })
    };
    for _ in 0..5 {
        gain(&mut m, false).unwrap();
    }
    assert!(gain(&mut m, false).is_none());
    let extra = gain(&mut m, true).unwrap();
    assert_eq!(weight(&m, PHONE, 4), 0.);
    assert!(m.destroy_piece(0, extra));
    assert_eq!(weight(&m, PHONE, 4), 0.);
    let another = m.players[0].item_cards().find(|p| p.id == PHONE).unwrap().uid;
    assert!(m.destroy_piece(0, another));
    assert_eq!(weight(&m, PHONE, 4), 1.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn fused_equipment_keeps_both_parts_out_of_the_stock() {
    let gd = season();
    let mut fusions = 0;
    for (id, rec) in gd.items().filter(|(_, rec)| rec["canFuse"] == true) {
        fusions += 1;
        let with = rec["fuseWith"].as_str().unwrap();
        let mut m = game(gd.clone());
        let before = [id, with].map(|id| weight(&m, id, 6));
        for part in [id, with] {
            m.acquire_item(0, part, ItemGain::default()).unwrap();
        }
        assert!(m.players[0].item_cards().any(|p| rec["fuseResult"] == p.id.as_str()), "{id}");
        assert_eq!([id, with].map(|id| weight(&m, id, 6)), before.map(|n| n - 1.), "{id}");
    }
    assert_eq!(fusions, 10);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_promotion_ticket_offers_only_equipment_in_stock() {
    let left = ["chess_item_1_01_e_a", PHONE, "chess_item_3_16_e_a"];
    let seats = [0, 1].map(|n| serde_json::from_value(json!({"playerId": n.to_string(), "seat": n})).unwrap());
    let mut m = Match::new(season(), MatchOptions { seed: 0 }, seats.into()).unwrap();
    m.state.phase = crate::match_state::Phase::Prep;
    m.players[0].shop.level = 4;
    put_board(&mut m, &["chess_char_1_01_a"]);
    let holder = m.players[0].board[0].1.uid;
    let mut taken = Vec::new();
    for (id, copies) in m.item_pool.shop_weights(4, &[]) {
        if !left.contains(&id) {
            taken.extend(std::iter::repeat_n(id.to_owned(), copies as usize));
        }
    }
    let taken = taken.iter().map(|id| m.state.new_piece(PieceKind::Item, id)).collect();
    let mut owner = m.state.new_piece(PieceKind::Chess, "chess_char_1_02_a");
    owner.items = Some(taken);
    m.players[1].hand[0] = Some(owner);
    let ticket = m.state.new_piece(PieceKind::Item, "chess_item_4_15_e_a");
    let uid = ticket.uid;
    m.players[0].hand[0] = Some(ticket);
    m.equip(0, uid, holder, None).unwrap();
    let slots = m.players[0].offers[0]["slots"].as_array().unwrap();
    let mut ids: Vec<_> = slots.iter().map(|s| s["id"].as_str().unwrap()).collect();
    ids.sort();
    assert_eq!(ids, left);
}

fn assert_slot_follows_the_copies(m: &mut Match, draws: usize, mut draw: impl FnMut(&mut Match)) {
    m.players[0].shop.level = 4;
    m.roll_shop(0, false);
    let mut seen = [0.; 4];
    for _ in 0..draws {
        draw(m);
        let slot = m.players[0].shop.slots.last().unwrap();
        assert_eq!(slot["kind"], "item");
        let item = m.gd.item(slot["id"].as_str().unwrap()).unwrap();
        seen[item["tier"].as_i64().unwrap() as usize - 1] += 1. / draws as f64;
    }
    for (share, copies) in seen.iter().zip([28., 53., 95., 95.]) {
        assert!((share - copies / 271.).abs() < 0.025, "{seen:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn refreshed_equipment_follows_the_copies() {
    assert_slot_follows_the_copies(&mut game(season()), 20_000, |m| m.roll_shop(0, false));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn equipment_replaced_by_command_follows_the_copies() {
    let mut m = game(season());
    m.players[0].band_id = Some("band_equipment".into());
    let skill = m.gd.band("band_equipment").unwrap()["skills"][0].clone();
    assert_slot_follows_the_copies(&mut m, 20_000, |m| {
        let old = m.players[0].shop.slots.last().unwrap()["id"].clone();
        let plan = m.draw_meta(|m, rng| m.command_plan(rng, 0, &skill, &json!({}))).unwrap();
        m.apply_command_plan(0, plan);
        assert_ne!(m.players[0].shop.slots.last().unwrap()["id"], old);
    });
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn equipment_of_a_special_refresh_follows_the_copies() {
    let mut m = game(season());
    m.state.phase = crate::match_state::Phase::Prep;
    put_board(&mut m, &["chess_char_1_01_a"]);
    let holder = m.players[0].board[0].1.uid;
    assert_slot_follows_the_copies(&mut m, 10_000, |m| {
        let record = m.state.new_piece(PieceKind::Item, "chess_item_5_09_e_a");
        let uid = record.uid;
        m.players[0].hand[0] = Some(record);
        m.equip(0, uid, holder, None).unwrap();
        assert!(m.players[0].find(uid).is_none());
    });
}
