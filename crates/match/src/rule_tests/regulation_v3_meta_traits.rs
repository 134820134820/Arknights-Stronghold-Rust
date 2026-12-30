// Garrison effects of the regulation season during preparation.
use super::{game, put_board, release};
use crate::flow::phases::Flow;
use crate::gamedata::GameData;
use crate::match_state::{Match, Phase};
use crate::player_state::PieceKind;
use serde_json::json;
use std::sync::Arc;

pub(super) fn season() -> Arc<GameData> {
    static DATA: std::sync::OnceLock<Arc<GameData>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        // Keep every source chess and target bond available in this fixture.
        let mut tables = release().raw().clone();
        Arc::make_mut(&mut tables)["config"]["bans"]["NORMAL"] = json!({"core": 0, "addon": 0});
        Arc::new(GameData::new(tables, "mode_multi_normal"))
    })
    .clone()
}

fn start_prep(m: &mut Match, round: i32) {
    m.state.phase = Phase::Prep;
    m.state.round = round;
    m.start_player_round(0, round);
}

fn acquire(m: &mut Match, base: &str, golden: bool) -> u64 {
    m.grant_chess(0, base, "trait-test", golden, false)
        .unwrap_or_else(|| panic!("could not gain {base} (elite={golden})"))
}

fn layers(m: &Match, id: &str) -> f64 {
    m.players[0].layers.get(id).copied().unwrap_or_default()
}

fn sell_gain(m: &mut Match, uid: u64) -> f64 {
    let before = m.players[0].funds;
    m.sell(0, uid).unwrap();
    m.players[0].funds - before
}

fn deploy(m: &mut Match, uid: u64, col: i32) {
    m.move_piece(0, uid, &json!({"area":"board","row":9,"col":col}), None)
        .unwrap_or_else(|e| panic!("deploy {uid} into column {col}: {e:?}"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gain_layers_before_the_bonds_activate() {
    let gd = season();
    for (id, bonds, count) in [
        ("chess_char_1_14_a", &["yanShip", "steadShip"][..], 2.),
        ("chess_char_1_18_a", &["siracusaShip"], 3.),
        ("chess_char_2_10_a", &["victoriaShip", "kjeragShip"], 4.),
        ("chess_char_3_13_a", &["siracusaShip", "swiftShip"], 6.),
        (
            "chess_char_6_14_a",
            &["kazimierzShip", "kjeragShip", "lethaniaShip"],
            8.,
        ),
    ] {
        for (golden, scale) in [(false, 1.), (true, 2.)] {
            let mut m = game(gd.clone());
            start_prep(&mut m, 2);
            acquire(&mut m, id, golden);
            for &bond in bonds {
                assert!(!m.players[0].bonds[bond].active, "{id} {bond}");
                assert_eq!(layers(&m, bond), count * scale, "{id} {bond}");
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn acquisition_upgrades_across_copies_and_caps() {
    let gd = season();
    for golden in [false, true] {
        let mut m = game(gd.clone());
        start_prep(&mut m, 2);
        for expected in [1., 2., 3., 4., 5., 6., 7., 8., 8.] {
            let before = layers(&m, "kjeragShip");
            let uid = acquire(&mut m, "chess_char_1_06_a", golden);
            assert_eq!(layers(&m, "kjeragShip") - before, expected);
            sell_gain(&mut m, uid);
        }
        for expected in [1, 1, 2, 2, 3, 3, 3] {
            let before = m.players[0].shop.free_refreshes;
            let uid = acquire(&mut m, "chess_char_2_08_a", golden);
            assert_eq!(m.players[0].shop.free_refreshes - before, expected);
            sell_gain(&mut m, uid);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn greyy_rolls_the_configured_equipment_pool_once_per_award() {
    let gd = season();
    let pool = [
        "chess_item_2_10_e_a",
        "chess_item_3_02_e_a",
        "chess_item_1_04_e_a",
    ];
    assert_eq!(
        gd.choices()["pools"]["pool_equip_greyy"]["items"],
        json!(pool)
    );
    for golden in [false, true] {
        let mut m = game(gd.clone());
        start_prep(&mut m, 2);
        acquire(&mut m, "chess_char_2_14_a", golden);
        let items: usize = m.players[0]
            .item_cards()
            .map(|p| {
                let base = p.id.strip_suffix("_b").map(|s| format!("{s}_a"));
                let id = base.as_deref().unwrap_or(&p.id);
                assert!(pool.contains(&id), "{id}");
                if base.is_some() { 2 } else { 1 }
            })
            .sum();
        assert_eq!(items, if golden { 2 } else { 1 });
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn prep_end_layers_require_deployment_and_active_bonds() {
    let gd = season();
    for (id, support, reserve, bonds, count) in [
        (
            "chess_char_1_05_a",
            &["chess_char_2_10_a", "chess_char_3_15_a"][..],
            &["chess_char_3_21_a"][..],
            &["victoriaShip"][..],
            3.,
        ),
        (
            "chess_char_1_08_a",
            &["chess_char_2_02_a", "chess_char_2_19_a"],
            &["chess_char_4_05_a"],
            &["iberiaShip"],
            3.,
        ),
        (
            "chess_char_1_09_a",
            &["chess_char_2_20_a", "chess_char_1_13_a"],
            &["chess_char_3_18_a", "chess_char_1_17_a"],
            &["arcaneShip", "skillfulShip"],
            1.,
        ),
        (
            "chess_char_2_01_a",
            &[
                "chess_char_1_19_a",
                "chess_char_3_01_a",
                "chess_char_1_07_a",
            ],
            &["chess_char_3_02_a", "chess_char_2_05_a"],
            &["lethaniaShip", "preciShip"],
            3.,
        ),
        (
            "chess_char_4_17_a",
            &["chess_char_1_17_a"],
            &["chess_char_2_13_a"],
            &["swiftShip"],
            12.,
        ),
        (
            "chess_char_5_16_a",
            &["chess_char_1_13_a", "chess_char_1_03_a"],
            &["chess_char_1_17_a", "chess_char_1_01_a"],
            &["skillfulShip", "indomShip"],
            12.,
        ),
        (
            "chess_char_6_01_a",
            &[
                "chess_char_2_02_a",
                "chess_char_2_19_a",
                "chess_char_1_17_a",
            ],
            &["chess_char_4_05_a", "chess_char_2_13_a"],
            &["iberiaShip", "swiftShip"],
            16.,
        ),
    ] {
        for (golden, scale) in [(false, 1.), (true, 2.)] {
            for mode in ["deployed", "inactive", "benched"] {
                let mut flow = Flow::new(game(gd.clone())).unwrap();
                let m = &mut flow.game;
                start_prep(m, 2);
                let owned = acquire(m, id, golden);
                match mode {
                    "deployed" => put_board(m, support),
                    "benched" => put_board(m, &[support, reserve].concat()),
                    _ => {}
                }
                if mode != "benched" {
                    deploy(m, owned, 5);
                }
                for &bond in bonds {
                    assert_eq!(
                        m.players[0].bonds[bond].active,
                        mode != "inactive",
                        "{id} {bond}"
                    );
                }
                let before: Vec<_> = bonds.iter().map(|b| layers(m, b)).collect();
                flow.apply_prep_end();
                for (&bond, previous) in bonds.iter().zip(before) {
                    let want = if mode == "deployed" {
                        count * scale
                    } else {
                        0.
                    };
                    assert_eq!(
                        layers(&flow.game, bond) - previous,
                        want,
                        "{id} {bond} {mode}"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn prep_end_layers_use_distinct_hand_and_board_inputs() {
    let gd = season();
    for (golden, scale) in [(false, 1.), (true, 2.)] {
        let mut flow = Flow::new(game(gd.clone())).unwrap();
        let m = &mut flow.game;
        start_prep(m, 2);
        put_board(
            m,
            &[
                "chess_char_1_04_a",
                "chess_char_2_06_a",
                "chess_char_1_17_a",
            ],
        );
        let flametail = acquire(m, "chess_char_5_24_a", golden);
        deploy(m, flametail, 5);
        acquire(m, "chess_char_1_18_a", false);
        acquire(m, "chess_char_1_14_a", false);
        flow.apply_prep_end();
        assert_eq!(layers(&flow.game, "kazimierzShip"), 4. * scale);
        assert_eq!(layers(&flow.game, "swiftShip"), 2. * scale);

        for heavy in [false, true] {
            let mut flow = Flow::new(game(gd.clone())).unwrap();
            let m = &mut flow.game;
            start_prep(m, 2);
            put_board(
                m,
                &[
                    "chess_char_2_02_a",
                    "chess_char_2_19_a",
                    "chess_char_2_20_a",
                ],
            );
            let thorns = acquire(m, "chess_char_5_04_a", golden);
            deploy(m, thorns, 5);
            if heavy {
                // The stage varies with the seed, so use its free legal tiles.
                for _ in 0..4 {
                    let uid = acquire(m, "chess_char_2_21_a", true);
                    let mut legal = crate::board::legal_tiles(
                        &m.deploy_map_for(&m.players[0], None),
                        crate::board::position_class(gd.chess("chess_char_2_21_a").unwrap()),
                    );
                    legal.sort_unstable();
                    let (row, col) = legal
                        .into_iter()
                        .find(|tile| {
                            !m.players[0]
                                .board
                                .iter()
                                .any(|(key, _)| crate::board::parse_key(key) == Some(*tile))
                        })
                        .unwrap();
                    m.move_piece(0, uid, &json!({"area":"board","row":row,"col":col}), None)
                        .unwrap();
                }
            }
            let total: f64 = m.players[0]
                .board
                .iter()
                .map(|(_, p)| m.players[0].sell_price_of(&m.gd, p))
                .sum();
            assert_eq!(total > 16., heavy);
            flow.apply_prep_end();
            for bond in ["iberiaShip", "arcaneShip"] {
                assert_eq!(layers(&flow.game, bond), total.min(16.) * scale);
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn first_refresh_by_the_player_grants_both_active_bonds_each_round_from_bench() {
    let gd = season();
    for (golden, count) in [(false, 3.), (true, 6.)] {
        let mut m = game(gd.clone());
        start_prep(&mut m, 2);
        put_board(
            &mut m,
            &[
                "chess_char_1_19_a",
                "chess_char_3_01_a",
                "chess_char_3_02_a",
                "chess_char_2_08_a",
                "chess_char_3_13_a",
                "chess_char_3_14_a",
            ],
        );
        acquire(&mut m, "chess_char_2_07_a", golden);
        for round in 2..=3 {
            start_prep(&mut m, round);
            m.refresh(0).unwrap();
            m.refresh(0).unwrap();
            for bond in ["siracusaShip", "lethaniaShip"] {
                assert_eq!(layers(&m, bond), f64::from(round - 1) * count, "{bond}");
            }
        }
        // The refresh a personnel record makes is the first of its round, and the button gives none after it.
        start_prep(&mut m, 4);
        let wearer = m.players[0].board[0].1.uid;
        let item = m
            .state
            .new_piece(crate::player_state::PieceKind::Item, "chess_item_5_09_e_a");
        let uid = item.uid;
        m.players[0].temp[0] = Some(item);
        for step in 0..2 {
            if step == 0 {
                m.equip(0, uid, wearer, None).unwrap();
            } else {
                m.refresh(0).unwrap();
            }
            for bond in ["siracusaShip", "lethaniaShip"] {
                assert_eq!(layers(&m, bond), 3. * count, "{bond}");
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sale_and_benched_prep_awards_go_into_next_round_income() {
    let gd = season();
    for (golden, count) in [(false, 1.), (true, 2.)] {
        let mut flow = Flow::new(game(gd.clone())).unwrap();
        let m = &mut flow.game;
        start_prep(m, 2);
        let chestnut = acquire(m, "chess_char_1_15_a", golden);
        assert_eq!(sell_gain(m, chestnut), 1.);
        assert_eq!(m.players[0].pending_funds, count);
        acquire(m, "chess_char_5_19_a", golden);
        flow.apply_prep_end();
        let m = &mut flow.game;
        assert_eq!(m.players[0].pending_funds, 2. * count);
        let before = m.players[0].funds;
        start_prep(m, 3);
        assert_eq!(m.players[0].funds - before, gd.income(3) + 2. * count);
        assert_eq!(m.players[0].pending_funds, 0.);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sell_price_stays_fixed_or_grows_only_to_the_form_cap() {
    let gd = season();
    for (golden, fixed, step, limit) in [(false, 2., 1., 3.), (true, 4., 2., 6.)] {
        let mut flow = Flow::new(game(gd.clone())).unwrap();
        let m = &mut flow.game;
        start_prep(m, 2);
        let vulcan = acquire(m, "chess_char_2_21_a", golden);
        assert_eq!(sell_gain(m, vulcan), fixed);
        let utage = acquire(m, "chess_char_2_16_a", golden);
        let ps = &m.players[0];
        let price = ps.sell_price_of(&gd, ps.piece_at(ps.find(utage).unwrap()).unwrap());
        flow.apply_prep_end();
        start_prep(&mut flow.game, 3);
        deploy(&mut flow.game, utage, 5);
        for round in 3..=7 {
            start_prep(&mut flow.game, round);
            flow.apply_prep_end();
            let ps = &flow.game.players[0];
            let current = ps.sell_price_of(&gd, ps.piece_at(ps.find(utage).unwrap()).unwrap());
            assert_eq!(current, (price + f64::from(round - 2) * step).min(limit));
        }
        start_prep(&mut flow.game, 8);
        assert_eq!(sell_gain(&mut flow.game, utage), limit);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_core_bond_left_out_keeps_layers_but_stays_out_of_the_tactic_draft() {
    let gd = season();
    for (golden, expected) in [(false, 8.), (true, 16.)] {
        let mut m = game(gd.clone());
        // The bond group of Kazimierz and Kjerag was not picked, that of Leithania was.
        m.state.disabled_bonds = vec!["kazimierzShip".into(), "kjeragShip".into()];
        start_prep(&mut m, 12);
        assert!(m.bond_in_pool("kazimierzShip"));
        assert!(!m.bond_playable("kazimierzShip"));
        assert!(m.bond_playable("lethaniaShip"));

        for copies in [1., 2.] {
            acquire(&mut m, "chess_char_6_14_a", golden);
            for bond in ["kazimierzShip", "kjeragShip", "lethaniaShip"] {
                assert_eq!(layers(&m, bond), copies * expected, "{bond}");
            }
        }
        // A grant that asks for an active bond still finds none.
        assert_eq!(m.add_layers(0, "kazimierzShip", 5., true, "item"), 0.);

        let pid = m.players[0].player_id.clone();
        let field = crate::fields::FieldSettlement::new(
            json!({
                "perPlayer": {
                    pid.as_str(): {
                        "killed": 1, "total": 1, "resolved": 1, "leaked": [], "perfect": true,
                        "layerGains": {"lethaniaShip": 4, "kazimierzShip": 3}
                    }
                }
            })
            .into(),
            [pid.as_str()].into_iter(),
        );
        m.finish_combat(&[field]);
        m.settle(None, None);
        assert_eq!(layers(&m, "lethaniaShip"), 2. * expected + 4.);
        assert_eq!(layers(&m, "kazimierzShip"), 2. * expected + 3.);

        // Tactic draft filtered with bond_playable never surfaces cards exclusively targeting core bonds left out.
        let mut rng = crate::Rng::new(20261204);
        for round in [3, 6, 9, 11] {
            let cards = crate::choices::tactic_draft_cards(
                &m.gd,
                &mut rng,
                32,
                m.state.stage_id.as_deref(),
                round,
                |b| m.bond_playable(b),
            );
            for c in cards {
                let eid = c["id"].as_str().unwrap();
                if let Some(targets) = crate::choices::card_target_bonds(&m.gd, eid) {
                    assert!(
                        targets.iter().any(|&b| m.bond_playable(b)),
                        "round {round} card {eid} targets only unplayable bonds {targets:?}"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn equipment_recipes_preserve_locations_and_delay() {
    use crate::player::acquire::ItemGain;
    let gd = season();
    let items = gd.raw()["items"].as_object().unwrap();
    let mut directions = 0;
    for (id, rec) in items.iter().filter(|(_, rec)| rec["canFuse"] == true) {
        directions += 1;
        let other = rec["fuseWith"].as_str().unwrap();
        let result = rec["fuseResult"].as_str().unwrap();
        for worn in [false, true] {
            for delayed in [false, true] {
                let mut m = game(gd.clone());
                start_prep(&mut m, 3);
                put_board(&mut m, &["chess_char_1_06_a"]);
                let host = m.players[0].board[0].1.uid;
                let first = m.acquire_item(0, other, ItemGain::default()).unwrap();
                if worn {
                    m.equip(0, first, host, None).unwrap();
                }
                let second = m
                    .acquire_item(
                        0,
                        id,
                        ItemGain {
                            defer_merge: delayed,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                if delayed {
                    assert!(m.players[0].find(first).is_some());
                    assert_eq!(
                        crate::map_piece(&m.players[0], second).unwrap().extra["pendingFusion"],
                        true
                    );
                    m.check_item_merges(0, true);
                }
                assert!(m.players[0].find(first).is_none());
                assert_eq!(
                    m.players[0].item_cards().filter(|p| p.id == result).count(),
                    1
                );
                assert!(
                    m.players[0].board[0]
                        .1
                        .items
                        .iter()
                        .flatten()
                        .next()
                        .is_none()
                );
            }
        }
    }
    assert_eq!(directions, 10);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn equipment_merge_overwrite_sale_and_full_inventory() {
    use crate::player::acquire::ItemGain;
    let gd = season();
    let mut m = game(gd);
    start_prep(&mut m, 3);
    put_board(&mut m, &["chess_char_1_06_a"]);
    let host = m.players[0].board[0].1.uid;
    let id = "chess_item_1_01_e_a";
    let first = m.acquire_item(0, id, ItemGain::default()).unwrap();
    m.equip(0, first, host, None).unwrap();
    let gold = m.acquire_item(0, id, ItemGain::default()).unwrap();
    assert!(
        m.players[0]
            .item_cards()
            .any(|p| p.uid == gold && p.id == "chess_item_1_01_e_b")
    );
    assert!(m.players[0].find(first).is_none());
    m.equip(0, gold, host, None).unwrap();
    let mut kept = Vec::new();
    let cap = m.gd.equip_slots("chess_char_1_06_a");
    for _ in 0..cap {
        let it = m
            .acquire_item(
                0,
                "chess_item_1_01_e_b",
                ItemGain {
                    displayed: true,
                    ..Default::default()
                },
            )
            .unwrap();
        // The last one overwrites: the player names the earliest worn piece (the first golden one).
        let replace = (worn_by(&m, host).len() == cap as usize).then_some(gold);
        m.equip(0, it, host, replace).unwrap();
        kept.push(it);
    }
    assert!(m.players[0].find(gold).is_none());
    for _ in 0..5 {
        m.acquire_item(
            0,
            "chess_item_1_01_e_b",
            ItemGain {
                displayed: true,
                ..Default::default()
            },
        )
        .unwrap();
    }
    m.players[0].shop.slots = vec![json!({"id":id,"kind":"item","basePrice":1,"sold":false})];
    m.players[0].funds = 10.;
    assert_eq!(m.buy(0, 0).unwrap_err().0, "HAND_FULL");
    m.sell(0, host).unwrap();
    for uid in kept {
        assert!(
            m.players[0]
                .temp
                .iter()
                .skip(5)
                .flatten()
                .any(|p| p.uid == uid)
        );
        assert!(m.players[0].temp_due(uid).is_finite());
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn unavailable_fusion_product_leaves_components_owned() {
    use crate::player::acquire::ItemGain;
    let gd = season();
    let mut data = gd.raw().clone();
    let rec = data["items"]
        .as_object()
        .unwrap()
        .values()
        .find(|r| r["canFuse"] == true)
        .unwrap();
    let (a, b, out) = (
        rec["id"].as_str().unwrap().to_owned(),
        rec["fuseWith"].as_str().unwrap().to_owned(),
        rec["fuseResult"].as_str().unwrap().to_owned(),
    );
    // A stock-limited product exercises the rule even when the season grants it unlimited stock.
    for (key, value) in [
        ("baseId", json!(out)),
        ("isGolden", json!(false)),
        ("hideInShop", json!(false)),
        ("shopExcluded", json!(false)),
        ("tier", json!(1)),
    ] {
        data["items"][&out][key] = value;
    }
    data["config"]["economy"]["itemPoolCopiesOverrides"][&out] = json!(0);
    let mut m = game(Arc::new(GameData::new(Arc::new(data), "mode_multi_normal")));
    start_prep(&mut m, 3);
    assert!(!m.can_gain_item(&out));
    m.acquire_item(0, &a, ItemGain::default()).unwrap();
    m.acquire_item(0, &b, ItemGain::default()).unwrap();
    assert!(m.players[0].item_cards().any(|p| p.id == a));
    assert!(m.players[0].item_cards().any(|p| p.id == b));
}

// Use the tier stock unless a piece has its own limit.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn season_limits_override_base_stock() {
    const MUELSYSE: &str = "chess_char_6_19_a";
    const DICE: &str = "chess_item_5_06_e_a";
    let mut data = season().raw().clone();
    let solo = GameData::new(Arc::new(data.clone()), "mode_single_20");
    let coop = GameData::new(Arc::new(data.clone()), "mode_multi_normal");
    assert_eq!((solo.pool_copies(MUELSYSE), coop.pool_copies(MUELSYSE)), (4, 8));
    // Another sixth-tier operator keeps its tier's five.
    assert_eq!(solo.pool_copies("chess_char_6_01_a"), 5);
    for (id, copies) in [
        ("3_15", 5),
        ("3_16", 6),
        ("5_05", 6),
        ("5_06", 5),
        ("5_09", 5),
        ("5_11", 5),
        ("5_12", 5),
        ("6_01", 5),
        ("6_07", 5),
        ("6_09", 5),
        // The overrides the season's table already has.
        ("2_06", 5),
        ("4_01", 7),
        ("4_02", 6),
        // The rest go by tier.
        ("5_01", 7),
        ("6_02", 3),
    ] {
        assert_eq!(solo.item_pool_copies(&format!("chess_item_{id}_e_a")), Some(copies), "{id}");
    }
    data["config"]["economy"]["poolCopiesOverrides"][MUELSYSE] = json!(3);
    data["config"]["economy"]["itemPoolCopiesOverrides"][DICE] = json!(2);
    let table = GameData::new(Arc::new(data), "mode_single_20");
    assert_eq!(table.pool_copies(MUELSYSE), 3);
    assert_eq!(table.item_pool_copies(DICE), Some(2));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn command_swap_uses_the_current_row_and_keeps_what_a_command_has_used() {
    use std::collections::BTreeSet;

    let gd = season();
    let mut m = game(gd);
    m.players[0].band_id = Some("band_random".into());
    m.state.round = 1;
    let offers = |m: &mut Match, choice: &str| -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        for _ in 0..128 {
            m.players[0].command_drafts.clear();
            assert!(m.open_skill_change_draft(0, choice));
            let view = m.command_draft_view(0);
            for card in crate::array(&view["cards"]) {
                seen.insert(card["effectId"].as_str().unwrap().to_owned());
            }
        }
        seen
    };

    m.state.phase = Phase::RoundStart;
    let before_prep = offers(&mut m, "skill_change_1");
    assert!(before_prep.contains("aceffect_band_103")); // Eunectes
    assert!(before_prep.contains("aceffect_band_14")); // Pith
    start_prep(&mut m, 1);
    let first = offers(&mut m, "skill_change_1");
    for id in ["aceffect_band_112", "aceffect_band_31", "aceffect_band_19"] {
        assert!(first.contains(id), "missing {id}");
    }
    for id in [
        "aceffect_band_103",
        "aceffect_band_14",
        "aceffect_band_7",
        "aceffect_band_72",
    ] {
        assert!(!first.contains(id), "unexpected {id}");
    }

    m.state.round = 4;
    m.players[0].shop.level = 4;
    assert!(m.bond_playable("egirShip"));
    let fourth = offers(&mut m, "skill_change_2");
    assert!(fourth.contains("aceffect_band_108")); // Nymph level 2
    assert!(!fourth.contains("aceffect_band_107"));
    assert!(fourth.contains("aceffect_band_68")); // Gladiia
    m.state.disabled_bonds.push("egirShip".into());
    assert!(!offers(&mut m, "skill_change_2").contains("aceffect_band_68"));

    let pick = |m: &mut Match, id: &str| {
        for _ in 0..256 {
            m.players[0].command_drafts.clear();
            assert!(m.open_skill_change_draft(0, "skill_change_1"));
            let view = m.command_draft_view(0);
            if let Some(i) = crate::array(&view["cards"])
                .iter()
                .position(|card| card["effectId"] == id)
            {
                m.pick_command(0, view["id"].as_str().unwrap(), i).unwrap();
                return;
            }
        }
        panic!("missing {id}");
    };

    pick(&mut m, "aceffect_band_70"); // Czerny
    m.players[0].funds = 10.;
    m.use_command(0, "aceffect_band_70", &json!({})).unwrap();
    assert_eq!(
        m.players[0].command["records"]["aceffect_band_70"]["currentCost"],
        2.
    );
    pick(&mut m, "aceffect_band_108");
    m.state.round = 8;
    m.sync_command(0);
    assert_eq!(m.players[0].command["currentEffectId"], "aceffect_band_109");
    m.players[0].command["records"]["aceffect_band_109"]["totalUsed"] = json!(1);
    pick(&mut m, "aceffect_band_70");
    let record = &m.players[0].command["records"]["aceffect_band_70"];
    assert_eq!(
        record,
        &json!({"currentCost":2.0, "used":0, "round":8, "readyRound":0, "totalUsed":1.0})
    );
    pick(&mut m, "aceffect_band_109");
    assert_eq!(m.players[0].command["records"]["aceffect_band_109"]["totalUsed"], 1);

    // 至纯凝结: once per match, however often the command is drawn.
    pick(&mut m, "aceffect_band_99");
    m.players[0].command["records"]["aceffect_band_99"]["totalUsed"] = json!(1);
    pick(&mut m, "aceffect_band_70");
    pick(&mut m, "aceffect_band_99");
    assert_eq!(m.command_view(0)["reason"], "exhausted");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn unavailable_default_band_falls_back_to_amiya() {
    let mut tables = release().raw().clone();
    let config = &mut Arc::make_mut(&mut tables)["config"];
    config["bandDraft"]["timeoutBandId"] = json!("band_bldsk");
    config["economy"]["defaultBandId"] = json!("band_bldsk");
    config["economy"]["defaultStartLp"] = json!(28);
    let gd = Arc::new(GameData::new(tables, "mode_multi_normal"));
    assert_eq!(gd.default_band_id(), "band_amiya");
    assert_eq!(gd.default_start_lp(), 25);
    assert_eq!(gd.start_lp("band_amiya"), 25);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_consumable_full_slot_rules() {
    use crate::player::acquire::ItemGain;
    let gd = season();
    let mut m = game(gd.clone());
    start_prep(&mut m, 5);
    m.players[0].board.clear();
    for slot in &mut m.players[0].hand {
        *slot = None;
    }
    let op_id = "chess_char_4_09_a";
    let wear_ids = [
        "chess_item_1_01_e_a",
        "chess_item_1_02_e_a",
        "chess_item_1_05_e_a",
        "chess_item_1_06_e_a",
    ];

    let uid_a = acquire(&mut m, op_id, false);
    let uid_b = acquire(&mut m, op_id, false);
    deploy(&mut m, uid_a, 3);
    deploy(&mut m, uid_b, 4);
    // Fill copy_a to 2/2 using two distinct regular items (so they don't merge); copy_b stays 0/2 FREE.
    let w1 = m.acquire_item(0, wear_ids[0], ItemGain::default()).unwrap();
    let w2 = m.acquire_item(0, wear_ids[1], ItemGain::default()).unwrap();
    m.equip(0, w1, uid_a, None).unwrap();
    m.equip(0, w2, uid_a, None).unwrap();

    let add_item = |m: &mut Match, id: &str| -> u64 {
        m.acquire_item(0, id, ItemGain::default())
            .expect("grant consumable")
    };
    // 盟约之币, 寻呼模块, 随身身份牌, 信标:
    // can_equip rejects the full copy_a and accepts the free copy_b.
    for item_id in [
        "chess_item_1_03_e_a",
        "chess_item_4_01_e_a",
        "chess_item_1_04_e_a",
        "chess_item_5_02_e_a",
    ] {
        let it_uid = add_item(&mut m, item_id);
        assert!(
            !m.can_equip(0, it_uid, uid_a),
            "{item_id} must not target full-slot unit"
        );
        assert!(
            m.equip(0, it_uid, uid_a, None).is_err(),
            "{item_id} equip() must also refuse full-slot unit"
        );
        assert_eq!(
            crate::map_piece(&m.players[0], uid_a)
                .unwrap()
                .items
                .as_ref()
                .map_or(0, Vec::len),
            2,
            "{item_id} refusal must keep existing equipment intact"
        );
        assert!(
            m.can_equip(0, it_uid, uid_b),
            "{item_id} must allow free-slot unit"
        );
        m.destroy_item(0, it_uid).unwrap();
    }

    // 拟态物质: with 2 copies (copy_a full, copy_b free), deny copy_a and pick copy_b.
    let mimic_uid = add_item(&mut m, "chess_item_5_03_e_a");
    assert!(
        !m.can_equip(0, mimic_uid, uid_a),
        "拟态物质 must reject full copy when free copy exists"
    );
    assert!(
        m.can_equip(0, mimic_uid, uid_b),
        "拟态物质 must allow free copy"
    );
    for proj_id in ["chess_item_5_04_e_a", "chess_item_5_04_e_b"] {
        let p_uid = add_item(&mut m, proj_id);
        assert!(
            !m.can_equip(0, p_uid, uid_a),
            "{proj_id}: a full carry asks what to destroy"
        );
        assert!(m.can_equip_replacing(0, p_uid, uid_a, Some(w1)));
        m.destroy_item(0, p_uid).unwrap();
    }

    // Now fill copy_b to 2/2 as well: ALL units are full.
    let w3 = m.acquire_item(0, wear_ids[2], ItemGain::default()).unwrap();
    let w4 = m.acquire_item(0, wear_ids[3], ItemGain::default()).unwrap();
    m.equip(0, w3, uid_b, None).unwrap();
    m.equip(0, w4, uid_b, None).unwrap();

    assert!(m.can_equip_replacing(0, mimic_uid, uid_a, Some(w1)));
    assert!(m.can_equip_replacing(0, mimic_uid, uid_b, Some(w3)));
}

/// A deployed 2-slot operator wearing two distinct pieces of equipment (no merge between them): (match, host, worn).
fn full_host() -> (Match, u64, Vec<u64>) {
    use crate::player::acquire::ItemGain;
    let gd = season();
    let mut m = game(gd);
    start_prep(&mut m, 5);
    m.players[0].board.clear();
    for slot in &mut m.players[0].hand {
        *slot = None;
    }
    let host = acquire(&mut m, "chess_char_4_09_a", false);
    deploy(&mut m, host, 3);
    assert_eq!(m.gd.equip_slots("chess_char_4_09_a"), 2);
    let mut worn = Vec::new();
    for id in ["chess_item_1_01_e_a", "chess_item_1_02_e_a"] {
        let it = m.acquire_item(0, id, ItemGain::default()).unwrap();
        m.equip(0, it, host, None).unwrap();
        worn.push(it);
    }
    (m, host, worn)
}

fn worn_by(m: &Match, host: u64) -> Vec<u64> {
    crate::map_piece(&m.players[0], host)
        .unwrap()
        .items
        .iter()
        .flatten()
        .map(|p| p.uid)
        .collect()
}

// Equipment onto an operator with no free slot needs the worn piece to destroy. An equip that names none or
// names a piece the item would not displace is refused, and nothing changes.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_full_target_takes_equipment_once_the_player_names_what_to_destroy() {
    use crate::player::acquire::ItemGain;
    let (mut m, host, worn) = full_host();
    let new = m
        .acquire_item(0, "chess_item_1_05_e_a", ItemGain::default())
        .unwrap();
    assert!(!m.can_equip(0, new, host), "no choice, no equip");
    let err = m.equip(0, new, host, None).unwrap_err();
    assert_eq!(
        err.1,
        Some("equip slots full: name the equipment to destroy")
    );
    assert!(
        m.equip(0, new, host, Some(new)).is_err(),
        "a piece the host does not wear"
    );
    assert_eq!(worn_by(&m, host), worn, "refusals change nothing");
    // The player chooses the later piece for replacement.
    assert!(m.can_equip_replacing(0, new, host, Some(worn[1])));
    m.equip(0, new, host, Some(worn[1])).unwrap();
    assert_eq!(worn_by(&m, host), [worn[0], new]);
    assert!(
        m.players[0].find(worn[1]).is_none(),
        "the named piece is destroyed"
    );
}

// A consumable (盟约之币: destroyed on equip, +1 fund) used on an operator with no free slot destroys the worn
// piece the player names. On a free slot it needs no name.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_consumable_on_a_full_target_destroys_the_named_equipment() {
    use crate::player::acquire::ItemGain;
    let (mut m, host, worn) = full_host();
    let coin = m
        .acquire_item(0, "chess_item_1_03_e_a", ItemGain::default())
        .unwrap();
    assert!(!m.can_equip(0, coin, host));
    assert!(m.equip(0, coin, host, None).is_err());
    assert_eq!(worn_by(&m, host), worn);
    let funds = m.players[0].funds;
    m.equip(0, coin, host, Some(worn[1])).unwrap();
    assert_eq!(
        worn_by(&m, host),
        [worn[0]],
        "the named piece is destroyed, the coin used up"
    );
    assert!(m.players[0].find(coin).is_none() && m.players[0].find(worn[1]).is_none());
    assert!(m.players[0].funds > funds);
    // A free slot now: nothing to name, nothing destroyed.
    let coin = m
        .acquire_item(0, "chess_item_1_03_e_a", ItemGain::default())
        .unwrap();
    assert!(m.can_equip(0, coin, host));
    m.equip(0, coin, host, None).unwrap();
    assert_eq!(worn_by(&m, host), [worn[0]]);
}

// The equipment bar's overflow does not block the ready press; what is still there when the battle starts is
// destroyed.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_overflow_does_not_block_the_ready_and_goes_when_the_battle_starts() {
    use crate::player::acquire::ItemGain;
    let gd = season();
    assert_eq!(gd.config()["version"]["family"], "regulation");
    let mut m = game(gd.clone());
    start_prep(&mut m, 3);
    let it = m
        .acquire_item(0, "chess_item_1_01_e_a", ItemGain::default())
        .unwrap();
    let ps = &mut m.players[0];
    let piece = ps.detach(ps.find(it).unwrap()).unwrap();
    ps.put_temp(crate::player::common::TEMP_SIZE, piece, true);
    assert_eq!(m.players[0].temp_pieces().count(), 1);
    m.set_ready(0, true).unwrap();
    assert!(m.players[0].ready);
    assert!(
        m.players[0].find(it).is_some(),
        "kept until the battle starts"
    );
    m.end_player_prep(0);
    assert!(
        m.players[0].find(it).is_none(),
        "destroyed when the battle starts"
    );
}

// garrison_174_a/_b (机械师, at preparation start) and garrison_200_a/_b (伊桑, when sold) share the
// SERVER_MOST_BOND effect. 绝技 (suntShip, countMode BOARD_ALL_CHESS) counts elites and has no member
// operators, so it never competes: selling 伊桑 with 3 绝技 and 2 助力 grants 罗比菈塔. Every trigger
// compares member bonds only.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn most_bond_skips_the_counting_only_bond_at_prep_start() {
    let gd = season();
    assert_eq!(gd.bond("suntShip").unwrap()["countMode"], "BOARD_ALL_CHESS");
    let mut m = game(gd.clone());
    m.players[0].shop.level = 6;
    put_board(
        &mut m,
        &[
            "chess_char_6_15_b",
            "chess_char_3_19_b",
            "chess_char_1_11_b",
            "chess_char_1_09_b",
        ],
    );
    let bonds = &m.players[0].bonds;
    let real = |id: &str| {
        gd.bond(id)
            .is_some_and(|b| b["countMode"] != "BOARD_ALL_CHESS")
    };
    let max_real = gd
        .bond_ids
        .iter()
        .filter(|id| real(id))
        .map(|id| bonds.get(id).map_or(0, |b| b.count))
        .max()
        .unwrap();
    assert!(
        bonds["suntShip"].count > max_real,
        "绝技 {} vs {max_real}",
        bonds["suntShip"].count
    );
    let most: Vec<_> = gd
        .bond_ids
        .iter()
        .filter(|id| real(id) && bonds.get(*id).is_some_and(|b| b.count == max_real))
        .cloned()
        .collect();
    let old: Vec<u64> = m.players[0].all_chess().iter().map(|p| p.uid).collect();
    m.emit_effect(0, "onPrepStart", json!({"round": 10}));
    let gained: Vec<_> = m.players[0]
        .all_chess()
        .into_iter()
        .filter(|p| !old.contains(&p.uid))
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(gained.len(), 1, "{gained:?}");
    let members = gd.chess(&gained[0]).unwrap()["bonds"].clone();
    assert!(
        most.iter()
            .any(|b| members.as_array().unwrap().iter().any(|x| x == b.as_str())),
        "{} ({members}) is not in {most:?}",
        gained[0]
    );
}

// band_sargon (娜仁图亚) gain_bond_cnt_shop_up_discount {count 3, value 3, bond sargonShip}: every 3 萨尔贡
// operators gained cut the current shop upgrade by 3, at most once per shop level.
// 1/3 at shop level I is still 1/3 after the upgrade to II: gains carry across levels until the discount.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sargon_discount_counts_gains_across_shop_levels() {
    let gd = season();
    let mut m = game(gd.clone());
    m.players[0].band_id = Some("band_sargon".into());
    m.state.round = 2;
    m.sync_command(0);
    start_prep(&mut m, 2);
    m.players[0].funds = 100.;
    let progress = |m: &Match| {
        crate::band_command_effects::shop_discount_progress(
            &m.players[0].counters,
            m.players[0].shop.level,
        )
    };
    let price = |m: &Match| crate::number(&m.players[0].shop.upgrade_price);
    let gain = |m: &mut Match, id: &str| {
        m.acquire_chess(0, id, false, "test")
            .unwrap_or_else(|| panic!("gain {id}"));
    };
    let level = m.players[0].shop.level;
    gain(&mut m, "chess_char_1_02_a");
    gain(&mut m, "chess_char_1_04_a"); // Only the first gain counts toward the 萨尔贡 discount.
    assert_eq!(progress(&m), 1.);
    m.level_up(0).unwrap();
    assert_eq!(m.players[0].shop.level, level + 1);
    assert_eq!(progress(&m), 1., "the count carries into the next level");
    let full = price(&m);
    gain(&mut m, "chess_char_2_03_a");
    assert_eq!((progress(&m), price(&m)), (2., full));
    gain(&mut m, "chess_char_2_04_a");
    assert_eq!(
        (progress(&m), price(&m)),
        (3., full - 3.),
        "the third gain takes 3 off this level"
    );
    gain(&mut m, "chess_char_1_02_a");
    assert_eq!(
        (progress(&m), price(&m)),
        (3., full - 3.),
        "once per level; the level shows the full count"
    );
    m.level_up(0).unwrap();
    assert_eq!(progress(&m), 0., "the next level starts anew");
    let full = price(&m);
    for (i, id) in [
        "chess_char_1_02_a",
        "chess_char_2_03_a",
        "chess_char_2_04_a",
    ]
    .into_iter()
    .enumerate()
    {
        gain(&mut m, id);
        assert_eq!(progress(&m), (i + 1) as f64);
    }
    assert_eq!(price(&m), full - 3.);
    // The full shop level counts nothing.
    m.players[0].shop.level = gd.max_shop_level();
    let before = m.players[0].counters.clone();
    gain(&mut m, "chess_char_1_02_a");
    assert_eq!(m.players[0].counters, before);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_worn_copy_keeps_its_tile_and_facing_but_returns_its_gear_on_promotion() {
    let mut m = game(season());
    start_prep(&mut m, 7);
    let id = "chess_char_4_02_a";
    let equipment = m
        .state
        .new_piece(crate::player_state::PieceKind::Item, "chess_item_3_04_e_a");
    let uid = equipment.uid;
    let mut left = super::chess(&mut m, id);
    left.items = Some(vec![equipment]);
    left.dir = Some("UP".into());
    let right = super::chess(&mut m, id);
    m.players[0].board = vec![("9,3".into(), left), ("9,5".into(), right)];
    let elite = acquire(&mut m, id, false);
    let ps = &m.players[0];
    let (cell, p) = ps.board.iter().find(|(_, p)| p.uid == elite).unwrap();
    assert_eq!(cell, "9,3");
    assert_eq!(p.dir(), "UP");
    assert!(p.items.as_ref().unwrap().is_empty());
    assert!(ps.temp.iter().flatten().any(|x| x.uid == uid));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_second_ration_merges_with_the_worn_copy_into_the_equipment_bar() {
    let mut m = game(season());
    start_prep(&mut m, 5);
    put_board(&mut m, &["chess_char_2_07_a"]);
    let src = "chess_char_3_02_a";
    acquire(&mut m, src, false);
    let ps = &mut m.players[0];
    let slot = ps
        .temp
        .iter_mut()
        .find(|p| p.as_ref().is_some_and(|p| p.id == "chess_item_3_04_e_a"))
        .unwrap();
    ps.board[0].1.items = Some(vec![slot.take().unwrap()]);
    acquire(&mut m, src, false);
    let ps = &m.players[0];
    assert!(ps.board[0].1.items.as_ref().unwrap().is_empty());
    assert_eq!(
        ps.temp
            .iter()
            .flatten()
            .filter(|x| x.id == "chess_item_3_04_e_b")
            .count(),
        1
    );
}

// 火力 needs three units in the 整备区 and 锐利 needs none. Gear waiting on the equipment bar is neither.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bench_tactics_count_units_but_not_unequipped_gear() {
    for (gear, tokens, chess, firepower, sharp) in [
        (1, 0, 0, false, true),
        (3, 0, 0, false, true),
        (3, 1, 0, false, false),
        (0, 1, 2, true, false),
    ] {
        let mut m = game(season());
        m.players[0].hand.fill(None);
        m.players[0].temp.fill(None);
        for i in 0..gear {
            m.players[0].temp[i] = Some(m.state.new_piece(PieceKind::Item, "chess_item_1_01_e_a"));
        }
        for i in 0..tokens + chess {
            let piece = if i < tokens {
                m.state.new_piece(PieceKind::Token, "token")
            } else {
                m.state.new_piece(PieceKind::Chess, "chess_char_1_01_a")
            };
            m.players[0].hand[i] = Some(piece);
        }
        for (id, expected) in [
            ("allybuff_select_13", firepower),
            ("allybuff_select_19", sharp),
        ] {
            let effect =
                json!({"id":id,"key":format!("choice:{id}"),"data":{"effectId":id},"params":{}});
            m.players[0].effects.push(effect.clone());
            assert!(m.update_tactic_gate(0, &effect));
            assert_eq!(
                m.players[0].effects.last().unwrap()["params"]["prepOk"],
                expected,
                "{id}: gear={gear} tokens={tokens} chess={chess}"
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mira_can_grant_a_free_refresh_at_round_start_unless_the_shop_was_frozen() {
    let mut base = game(season());
    start_prep(&mut base, 9);
    put_board(&mut base, &["chess_char_2_07_a", "chess_char_5_14_a"]);
    base.recompute_player(0);
    assert!(base.players[0].bonds["miraShip"].active);
    base.players[0].layers.insert("miraShip".into(), 2.);
    let free = [false, true].map(|frozen| {
        (1..=1000)
            .map(|seed| {
                let mut m = base.clone();
                m.rng = crate::match_state::MatchRng::new(seed);
                m.players[0].shop.frozen = frozen;
                start_prep(&mut m, 10);
                m.players[0].shop.free_refreshes
            })
            .sum::<i32>()
    });
    // 18% plus 0.25% per layer.
    assert!((140..230).contains(&free[0]), "{free:?}");
    assert_eq!(free[1], 0);
}

// Slots of a frozen shop filled at the round start do not make the next refresh free.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn filling_the_bought_slots_of_a_frozen_shop_does_not_roll_mira() {
    let mut base = game(season());
    start_prep(&mut base, 9);
    put_board(&mut base, &["chess_char_2_07_a", "chess_char_5_14_a"]);
    assert!(base.players[0].bonds["miraShip"].active);
    base.players[0].layers.insert("miraShip".into(), 1000.); // The roll always succeeds.
    base.players[0].shop.free_refreshes = 0;
    base.players[0].funds = 100.;
    for freeze in [true, false] {
        let mut m = base.clone();
        if freeze {
            m.freeze(0).unwrap();
        }
        m.buy(0, 0).unwrap();
        let before = m.players[0].shop.slots.clone();
        m.end_player_prep(0);
        assert!(m.players[0].shop.slots[0].is_null());
        start_prep(&mut m, 10);
        let shop = &m.players[0].shop;
        assert!(shop.slots.iter().all(|s| s["id"].is_string() && s["sold"] == false));
        assert_eq!(shop.free_refreshes, i32::from(!freeze));
        if freeze {
            assert!(before.len() > 1);
            for (old, new) in before.iter().zip(&shop.slots).skip(1) {
                assert_eq!((&old["kind"], &old["id"]), (&new["kind"], &new["id"]));
            }
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_special_refresh_waits_for_the_players_own_refresh() {
    let mut base = game(season());
    start_prep(&mut base, 7);
    acquire(&mut base, "chess_char_4_09_a", false);
    let kjerag = |m: &Match| {
        let ps = &m.players[0];
        ps.shop
            .slots
            .iter()
            .filter_map(|s| ps.chess(&m.gd, s["id"].as_str()?))
            .filter(|r| {
                r["bonds"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("kjeragShip"))
            })
            .count()
    };
    let mut without = 0;
    for seed in 1..=100 {
        let mut m = base.clone();
        m.rng = crate::match_state::MatchRng::new(seed);
        start_prep(&mut m, 8);
        without += i32::from(kjerag(&m) == 0);
        m.refresh(0).unwrap();
        assert!(kjerag(&m) > 0, "seed {seed}");
        assert!(!m.players[0].shop.extra.contains_key("bondRefresh"));
    }
    assert!(without > 0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn layer_steps_reached_before_a_view_pay_nothing_and_later_ones_pay_once() {
    // Lineups are board members of each bond. The step sizes are 25 and 100 layers.
    let gd = season();
    for (bond, step, lineup) in [
        (
            "victoriaShip",
            25.,
            [
                "chess_char_1_05_a",
                "chess_char_4_14_a",
                "chess_char_6_07_a",
            ],
        ),
        (
            "kjeragShip",
            100.,
            [
                "chess_char_1_06_a",
                "chess_char_3_07_a",
                "chess_char_4_09_a",
            ],
        ),
    ] {
        let mut m = game(gd.clone());
        start_prep(&mut m, 12);
        put_board(&mut m, &lineup);
        assert!(m.players[0].bonds[bond].active, "{bond}");
        let gear = |m: &Match| m.players[0].temp.iter().flatten().count();
        m.players[0].layers.insert(bond.into(), 2. * step + 1.);
        m.settle_observed_layer_rewards(0, false);
        m.add_layers(0, bond, 1., true, "item");
        assert_eq!(gear(&m), 0, "{bond}");
        for _ in 0..2 {
            m.add_layers(0, bond, step / 2., true, "item");
        }
        assert_eq!(gear(&m), 1, "{bond}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_refreshing_command_settles_as_the_players_refresh() {
    for (band, effect) in [
        ("band_support", "aceffect_band_74"),
        ("band_yan", "aceffect_band_79"),
        ("band_high", "aceffect_band_106"),
    ] {
        let mut m = game(season());
        m.players[0].band_id = Some(band.into());
        start_prep(&mut m, 2);
        put_board(
            &mut m,
            &["chess_char_1_19_a", "chess_char_3_01_a", "chess_char_3_02_a"],
        );
        acquire(&mut m, "chess_char_2_07_a", false);
        start_prep(&mut m, 3);
        m.begin_command_prep(0);
        m.players[0].funds = 20.;
        m.freeze(0).unwrap();
        let before = layers(&m, "lethaniaShip");
        m.use_command(0, effect, &json!({})).unwrap();
        assert!(!m.players[0].shop.frozen, "{effect}");
        assert!(m.players[0].shop.slots.iter().all(|s| s["frozen"] != true));
        assert_eq!(m.players[0].round["refreshes"], json!(1.), "{effect}");
        let gained = layers(&m, "lethaniaShip") - before;
        assert_eq!(gained, 3., "{effect}");
        m.refresh(0).unwrap();
        assert_eq!(layers(&m, "lethaniaShip") - before, gained, "{effect}");
    }
}

// The goods a command promises stay on the shelf beside the slot 奇迹 fills.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_refreshing_command_keeps_its_promise_beside_mira() {
    let mut base = game(season());
    base.players[0].band_id = Some("band_support".into());
    start_prep(&mut base, 9);
    put_board(&mut base, &["chess_char_2_07_a", "chess_char_5_14_a"]);
    base.begin_command_prep(0);
    base.players[0].layers.insert("miraShip".into(), 100.);
    base.players[0].shop.level = 4;
    base.players[0].funds = 20.;
    for seed in 1..=50 {
        let mut m = base.clone();
        m.rng = crate::match_state::MatchRng::new(seed);
        m.use_command(0, "aceffect_band_74", &json!({})).unwrap();
        let tiers: Vec<_> = m.players[0]
            .shop
            .slots
            .iter()
            .filter(|s| s["kind"] == "chess")
            .map(|s| m.gd.tier_of(s["id"].as_str().unwrap()))
            .collect();
        assert_eq!(tiers.last(), Some(&4), "seed {seed}");
        assert!(tiers.contains(&5), "seed {seed}: {tiers:?}");
    }
}

// 灵知 promises 谢拉格 operators on the next refresh. What else fills slots on that refresh leaves them there.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_special_refresh_keeps_its_operators_beside_other_refresh_effects() {
    let bonds = |m: &Match, bond: &str| {
        let ps = &m.players[0];
        ps.shop
            .slots
            .iter()
            .filter_map(|s| ps.chess(&m.gd, s["id"].as_str()?))
            .filter(|r| r["bonds"].as_array().unwrap().contains(&json!(bond)))
            .count()
    };
    let pepe = season().raw()["bands"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, b)| {
            crate::array(&b["buffs"])
                .iter()
                .any(|b| b["key"] == "shop_up_bond_refresh_once")
        })
        .unwrap()
        .0
        .clone();
    for mira in [false, true] {
        let mut base = game(season());
        if !mira {
            base.players[0].band_id = Some(pepe.clone());
        }
        start_prep(&mut base, 9);
        base.players[0].shop.level = 4;
        if mira {
            put_board(&mut base, &["chess_char_2_07_a", "chess_char_5_14_a"]);
            base.players[0].layers.insert("miraShip".into(), 100.);
        }
        acquire(&mut base, "chess_char_4_09_a", true);
        for seed in 1..=100 {
            let mut m = base.clone();
            m.rng = crate::match_state::MatchRng::new(seed);
            start_prep(&mut m, 10);
            if !mira {
                m.players[0].counters.insert("band:pepe:special".into(), json!(1.));
            }
            m.refresh(0).unwrap();
            assert!(bonds(&m, "kjeragShip") >= 2, "mira {mira}, seed {seed}");
            if mira {
                let shop = &m.players[0].shop;
                let last = shop.slots.iter().rfind(|s| s["kind"] == "chess").unwrap();
                assert_eq!(m.gd.tier_of(last["id"].as_str().unwrap()), 4, "seed {seed}");
            }
        }
    }
}

// 夕 copies an operator with its equipment. The copied equipment merges when the next preparation starts.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn copied_equipment_waits_for_the_next_preparation_to_merge() {
    use crate::player::acquire::ItemGain;
    let id = "chess_item_1_01_e_a";
    let mut m = game(season());
    m.players[0].band_id = Some("band_copy".into());
    start_prep(&mut m, 3);
    put_board(&mut m, &["chess_char_1_06_a"]);
    m.begin_command_prep(0);
    let host = m.players[0].board[0].1.uid;
    let need = m.item_merge_need(id).unwrap();
    for i in 0..need - 1 {
        let item = m.acquire_item(0, id, ItemGain::default()).unwrap();
        if i == 0 {
            m.equip(0, item, host, None).unwrap();
        }
    }
    let held = |m: &Match, id: &str| {
        let ps = &m.players[0];
        let worn = ps.all_chess().into_iter().flat_map(|p| p.items.iter().flatten());
        ps.item_cards().chain(worn).filter(|p| p.id == id).count()
    };
    let golden = "chess_item_1_01_e_b";
    let view = m.command_view(0);
    let target = crate::array(&view["targets"])
        .iter()
        .find(|t| t["uid"] == host)
        .unwrap()
        .clone();
    m.use_command(0, "aceffect_band_96", &target).unwrap();
    assert_eq!((held(&m, id), held(&m, golden)), (need, 0));
    m.end_player_prep(0);
    start_prep(&mut m, 4);
    m.check_item_merges(0, true);
    assert_eq!((held(&m, id), held(&m, golden)), (0, 1));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_command_draft_offers_only_commanders_of_the_mode() {
    let single = Arc::new(GameData::new(release().raw().clone(), "mode_single_20"));
    for (gd, offered) in [(season(), true), (single, false)] {
        let mut m = game(gd);
        m.players[0].band_id = Some("band_random".into());
        start_prep(&mut m, 4);
        let seen = (0..512).any(|_| {
            m.players[0].command_drafts.clear();
            assert!(m.open_skill_change_draft(0, "skill_change_1"));
            crate::array(&m.players[0].command_drafts[0]["cards"])
                .iter()
                .any(|id| id == "aceffect_band_94")
        });
        assert_eq!(seen, offered);
    }
}

// 简易通讯机 draws another operator of the holder's first bond.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn communicator_draws_another_operator_of_the_first_bond() {
    use crate::player::acquire::ItemGain;
    let mut m = game(season());
    start_prep(&mut m, 5);
    m.players[0].shop.level = 4;
    put_board(&mut m, &["chess_char_2_17_a"]);
    let host = m.players[0].board[0].1.uid;
    let mut drawn = std::collections::BTreeSet::new();
    for _ in 0..40 {
        for slot in m.players[0].hand.iter_mut() {
            *slot = None;
        }
        let item = m.acquire_item(0, "chess_item_2_06_e_a", ItemGain::default()).unwrap();
        m.equip(0, item, host, None).unwrap();
        drawn.extend(m.players[0].hand.iter().flatten().filter(|p| p.kind == PieceKind::Chess).map(|p| p.id.clone()));
    }
    assert!(drawn.len() > 1 && !drawn.contains("chess_char_2_17_a"), "{drawn:?}");
    for id in &drawn {
        let chess = m.gd.chess(id).unwrap();
        assert!(crate::array(&chess["bonds"]).contains(&json!("visiShip")), "{id}");
        assert_ne!(chess["charId"], "char_4147_mitm", "{id}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn siege_counts_victoria_tiers_for_both_bonds() {
    let siege = "chess_char_5_14_a";
    for (golden, per_tier) in [(false, 2.), (true, 4.)] {
        for (lineup, tiers) in [
            (&["chess_char_2_07_a"][..], 1.),
            (&["chess_char_2_07_a", "chess_char_1_05_a", "chess_char_4_15_a"], 3.),
        ] {
            let mut m = game(season());
            start_prep(&mut m, 7);
            let id = if golden { "chess_char_5_14_b" } else { siege };
            put_board(&mut m, &[lineup, &[id]].concat());
            assert!(m.players[0].bonds["miraShip"].active);
            m.trigger_garrisons(0, m.players[0].board.last().unwrap().1.uid, "SERVER_PREP_FIN");
            assert_eq!(layers(&m, "miraShip"), per_tier * tiers);
            let victoria = if tiers > 1. { per_tier * tiers } else { 0. };
            assert_eq!(layers(&m, "victoriaShip"), victoria);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mira_puts_the_shops_tier_in_the_last_slot_of_every_new_shop() {
    let mut base = game(season());
    start_prep(&mut base, 11);
    put_board(&mut base, &["chess_char_2_07_a", "chess_char_5_14_a"]);
    base.players[0].layers.insert("miraShip".into(), 100.);
    base.players[0].shop.level = 5;
    let last = |m: &Match| {
        let shop = &m.players[0].shop;
        let slot = shop.slots.iter().rfind(|s| s["kind"] == "chess").unwrap();
        m.gd.tier_of(slot["id"].as_str().unwrap())
    };
    for seed in 1..=50 {
        let mut m = base.clone();
        m.rng = crate::match_state::MatchRng::new(seed);
        start_prep(&mut m, 12);
        assert_eq!(last(&m), 5, "round start, seed {seed}");
        m.refresh(0).unwrap();
        assert_eq!(last(&m), 5, "refresh, seed {seed}");
        m.freeze(0).unwrap();
        let kept = m.players[0].shop.slots.clone();
        start_prep(&mut m, 13);
        for (old, new) in kept.iter().zip(&m.players[0].shop.slots) {
            assert_eq!(old["id"], new["id"], "frozen, seed {seed}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_personnel_record_thaws_the_shop() {
    use crate::player::acquire::ItemGain;
    let mut m = game(season());
    start_prep(&mut m, 9);
    put_board(&mut m, &["chess_char_3_01_a"]);
    let host = m.players[0].board[0].1.uid;
    let item = m.acquire_item(0, "chess_item_5_09_e_a", ItemGain::default()).unwrap();
    m.freeze(0).unwrap();
    m.equip(0, item, host, None).unwrap();
    let shop = &m.players[0].shop;
    assert!(!shop.frozen);
    assert!(shop.slots.iter().all(|s| s["frozen"] != true));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_command_draft_leaves_out_commands_whose_rounds_are_over() {
    let mut m = game(season());
    m.players[0].band_id = Some("band_random".into());
    for (round, tea, forge) in [(2, true, true), (3, false, true), (13, false, true), (14, false, false)] {
        start_prep(&mut m, round);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..512 {
            m.players[0].command_drafts.clear();
            assert!(m.open_skill_change_draft(0, "skill_change_1"));
            for id in crate::array(&m.players[0].command_drafts[0]["cards"]) {
                seen.insert(id.as_str().unwrap().to_owned());
            }
        }
        assert_eq!(seen.contains("aceffect_band_8"), tea, "round {round}");
        assert_eq!(seen.contains("aceffect_band_77"), forge, "round {round}");
    }
}

// 升华 and 整备 take effect on the very next purchase, also when it is the copy that would complete a merge.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_next_purchase_upgrades_before_merging() {
    use crate::player::acquire::ItemGain;
    for (key, kind, id, golden) in [
        ("effect:builtin_next_buy_elite", "chess", "chess_char_1_19_a", "chess_char_1_19_b"),
        ("effect:builtin_next_buy_golden_item", "item", "chess_item_1_01_e_a", "chess_item_1_01_e_b"),
    ] {
        let mut m = game(season());
        start_prep(&mut m, 11);
        let copies = if kind == "chess" {
            for _ in 0..2 {
                acquire(&mut m, id, false);
            }
            2
        } else {
            m.acquire_item(0, id, ItemGain::default()).unwrap();
            1
        };
        m.players[0].funds = 20.;
        m.players[0].effects.push(json!({"id":"card","key":key,"counter":1,"params":{"count":1}}));
        let held = |m: &Match, id: &str| {
            let ps = &m.players[0];
            ps.hand.iter().chain(&ps.temp).flatten().filter(|p| p.id == id).count()
        };
        assert!(m.set_shop_slot(0, 0, kind, Some(id), None, None));
        m.buy(0, 0).unwrap();
        assert_eq!((held(&m, id), held(&m, golden)), (copies, 1), "{kind}");
        assert!(m.players[0].effects.is_empty(), "{kind}");
        assert!(m.players[0].offers.is_empty(), "{kind}");
        // The card is spent: the next copy merges as usual.
        assert!(m.set_shop_slot(0, 0, kind, Some(id), None, None));
        m.buy(0, 0).unwrap();
        assert_eq!((held(&m, id), held(&m, golden)), (0, 2), "{kind}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bounty_drafts_leave_out_the_modes_inactive_enemies() {
    let gd = season();
    let mut rng = simcore_model::rng::Rng::new(1);
    for round in [6, 9] {
        for _ in 0..200 {
            for card in crate::choices::bounty_draft_cards(&gd, &mut rng, 6, &json!({"bountyDraft":"hunterEarly"}), round) {
                let enemy = card["enemyKey"].as_str().unwrap();
                assert!(!gd.inactive_enemies.contains(enemy), "{enemy}");
            }
        }
    }
}

/// 信标 hands on the operator it takes: a teammate gets it next round even if everyone else has emptied the pool.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_beacon_delivers_its_operator_from_an_emptied_pool() {
    use crate::{match_state::MatchOptions, player::acquire::ItemGain, player_state::Seat};

    let seats: Vec<Seat> = ["a", "b"]
        .into_iter()
        .enumerate()
        .map(|(seat, id)| serde_json::from_value(json!({"playerId": id, "seat": seat})).unwrap())
        .collect();
    let mut m = Match::new(season(), MatchOptions { seed: 0 }, seats).unwrap();
    start_prep(&mut m, 8);
    let id = "chess_char_4_09_a";
    let held = |m: &Match| m.players[1].all_chess().iter().filter(|p| p.id == id).count();
    let uid = acquire(&mut m, id, false);
    deploy(&mut m, uid, 3);
    let left = m.pool.left(id);
    let beacon = m.acquire_item(0, "chess_item_5_02_e_a", ItemGain::default()).unwrap();
    m.equip(0, beacon, uid, None).unwrap();
    assert_eq!(m.pool.left(id), left, "the copy travels with the operator");
    m.pool.take(id, left, false);
    assert_eq!((m.pool.left(id), held(&m)), (0, 0));
    start_prep(&mut m, 9);
    m.emit_effect(0, "onRoundStart", json!({"round": 9}));
    assert_eq!(held(&m), 1);
    assert!(!m.players[0].effects.iter().any(|e| e["key"] == "effect:builtin_gift"));
    m.pool.give(id, left);
    assert_eq!(m.pool.left(id), left);
}
