// These tests read the season data and are ignored unless asked for; set SIMCORE_DATA to run them.
use crate::{
    board,
    gamedata::GameData,
    match_state::{Match, MatchOptions},
    player_state::{Piece, PieceKind, Seat},
};
use serde_json::{Value, json};
use simcore_season::Season;
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

mod account_skills;
mod battle_loadouts;
mod bench;
mod communicator;
mod electrify;
mod item_slot;
mod layout_moves;
mod lineup_reads;
mod movement;
mod bond_effects;
mod regulation_v3_meta_traits;
mod team_share;
mod temp_layers;

fn release_dir() -> PathBuf {
    std::env::var_os("SIMCORE_DATA")
        .expect("set SIMCORE_DATA to the season release")
        .into()
}

fn release() -> &'static Season {
    static DATA: OnceLock<Season> = OnceLock::new();
    DATA.get_or_init(|| Season::open(&release_dir()).unwrap())
}

fn season() -> Arc<GameData> {
    release().modes.get("mode_multi_normal").unwrap()
}

fn game(gd: Arc<GameData>) -> Match {
    seeded_game(gd, 0)
}

fn seeded_game(gd: Arc<GameData>, seed: u32) -> Match {
    let seat: Seat = serde_json::from_value(json!({"playerId": "p", "seat": 0})).unwrap();
    Match::new(gd, MatchOptions { seed }, vec![seat]).unwrap()
}

fn chess(m: &mut Match, id: &str) -> Piece {
    m.state.new_piece(PieceKind::Chess, id)
}

fn put_board(m: &mut Match, ids: &[&str]) {
    for (i, id) in ids.iter().enumerate() {
        let piece = chess(m, id);
        m.players[0]
            .board
            .push((board::tile_key((9, 2 + i as i32)), piece));
    }
    m.recompute_player(0);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_shop_garrisons() {
    let gd = season();
    for (golden, multiplier) in [(false, 1), (true, 2)] {
        let mut m = game(gd.clone());
        m.players[0].shop.level = 3;
        assert!(
            m.grant_chess(0, "chess_char_2_24_a", "test", golden, false)
                .is_some()
        );
        assert_eq!(
            m.players[0].layers.get("yanShip"),
            Some(&f64::from(3 * multiplier))
        );
        let coins = |m: &Match| {
            m.players[0]
                .item_cards()
                .map(|p| match p.id.as_str() {
                    "chess_item_1_03_e_a" => 1,
                    "chess_item_1_03_e_b" => 2, // two coins auto-merge in inventory
                    _ => 0,
                })
                .sum::<usize>()
        };
        let before = coins(&m);
        assert!(
            m.grant_chess(0, "chess_char_3_27_a", "test", golden, false)
                .is_some()
        );
        assert_eq!(coins(&m) - before, multiplier as usize);
    }
    for (id, bench, expected) in [
        ("chess_char_1_20_a", false, 1.0),
        ("chess_char_1_20_a", true, 0.0),
        ("chess_char_1_20_b", true, 1.0),
    ] {
        let mut m = game(gd.clone());
        put_board(&mut m, &["chess_char_1_07_a", "chess_char_2_05_a"]);
        let carrier = chess(&mut m, id);
        if bench {
            m.players[0].hand[0] = Some(carrier);
        } else {
            m.players[0].board.push((board::tile_key((9, 3)), carrier));
        }
        m.recompute_player(0);
        assert!(m.players[0].bonds["preciShip"].active);
        let layers = |m: &Match, bond: &str| m.players[0].layers.get(bond).copied().unwrap_or(0.);
        let before = layers(&m, "preciShip");
        m.emit_effect(0, "onPrepEnd", json!({"round": 2}));
        assert_eq!(layers(&m, "preciShip") - before, expected);
        assert_eq!(layers(&m, "raidShip"), 0.);
    }
}

// 调和 maniShip, 协防干员 emptyShip, 独行 soloShip and 绝技 suntShip are bonds without layers. Every
// grant to them is lost, both in the match and from a battle.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn no_stack_class_bonds_never_hold_layers() {
    let gd = season();
    for id in ["maniShip", "emptyShip", "soloShip", "suntShip"] {
        assert!(gd.no_stack(id), "{id}");
    }
    assert!(!gd.no_stack("ursusShip"));
    let mut m = seeded_game(gd.clone(), 6);
    assert!(
        m.bond_playable("ursusShip"),
        "fixture needs an enabled Ursus bond"
    );
    for id in ["maniShip", "emptyShip", "soloShip", "suntShip"] {
        assert_eq!(m.add_layers(0, id, 5., false, "test"), 0.);
        assert!(!m.players[0].layers.contains_key(id));
    }
    assert_eq!(m.add_layers(0, "ursusShip", 5., false, "test"), 5.);
    m.state.last_results = vec![(
        "p".into(),
        json!({"layerGains": {"soloShip": 3, "ursusShip": 2}}),
    )];
    m.settle(None, None);
    assert!(!m.players[0].layers.contains_key("soloShip"));
    assert_eq!(m.players[0].layers["ursusShip"], 7.);
}

// 夏栎 garrison_130_a: with 调和 and 乌萨斯 both active, the layer goes to 乌萨斯. 调和 is noStack, so a grant to it
// is lost and it is not a candidate.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn no_stack_class_most_layer_grant_skips_no_stack_bonds() {
    let gd = season();
    let mut m = seeded_game(gd.clone(), 6);
    assert!(
        m.bond_playable("ursusShip"),
        "fixture needs an enabled Ursus bond"
    );
    put_board(
        &mut m,
        &[
            "chess_char_3_22_a",
            "chess_char_1_16_a",
            "chess_char_2_20_a",
            "chess_char_3_25_a",
        ],
    );
    let carrier = chess(&mut m, "chess_char_1_11_a");
    m.players[0].hand[0] = Some(carrier);
    m.recompute_player(0);
    assert!(m.players[0].bonds["maniShip"].active);
    assert!(m.players[0].bonds["ursusShip"].active);
    m.add_layers(0, "maniShip", 3., true, "test");
    m.emit_effect(0, "onPrepEnd", json!({"round": 2}));
    assert!(!m.players[0].layers.contains_key("maniShip"));
    assert_eq!(m.players[0].layers.get("ursusShip").copied(), Some(1.));
}

// Elite 酒神 chess_char_6_07_b carries garrison_158_b and garrison_159_b, both SERVER_GAIN_RANDOM_EQUIP
// with an empty blackboard: one item per row, two in all.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn split_text_class_elite_dionysus_gains_two_items_a_prep() {
    let gd = season();
    for (id, want) in [("chess_char_6_07_a", 1), ("chess_char_6_07_b", 2)] {
        let mut m = game(gd.clone());
        m.players[0].shop.level = 3;
        put_board(&mut m, &[id]);
        let before = m.players[0].item_cards().count();
        m.emit_effect(0, "onPrepStart", json!({"round": 3}));
        let items = m.players[0].item_cards().count() - before;
        assert_eq!(items, want, "{id}");
    }
}

// Nymph can choose a visible walkable
// tile. Hidden tiles and route entrances
// and exits are ineligible even if
// they would otherwise permit movement.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tile_target_class_fear_tile_excludes_the_gates() {
    let gd = season();
    let mut m = game(gd.clone());
    m.state.stage_id = Some("act3autochess_m01".into());
    let skill = crate::band_commands::skill_rows(&gd)
        .find(|s| s["effectId"] == "aceffect_band_107")
        .unwrap()
        .clone();
    let stage = gd.stage("act3autochess_m01").unwrap();
    let targets = m.command_targets(0, &skill);
    assert!(!targets.is_empty());
    let mut keys = std::collections::BTreeSet::new();
    for t in &targets {
        let tile = board::stage_tile(
            stage,
            (
                t["row"].as_i64().unwrap() as i32,
                t["col"].as_i64().unwrap() as i32,
            ),
        );
        keys.insert(tile["tileKey"].as_str().unwrap().to_owned());
    }
    assert!(
        !keys.contains("tile_start") && !keys.contains("tile_end"),
        "{keys:?}"
    );
    assert!(keys.contains("tile_road"), "{keys:?}");
}

// 紧急调度券 chess_item_2_02_e_a gives one of the displayed operators and that slot empties. A displayed
// operator with no copy left cannot be gained: its slot stays and another is drawn.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shop_ticket_class_emergency_ticket_grants_before_clearing() {
    let gd = season();
    for seed in 0..12 {
        let mut m = game(gd.clone());
        m.rng.meta = simcore_model::rng::Rng::new(seed);
        m.state.phase = crate::match_state::Phase::Prep;
        m.state.static_inactive_bonds.clear();
        m.state.disabled_bonds.clear();
        put_board(&mut m, &["chess_char_1_16_a"]);
        let target = m.players[0].board[0].1.uid;
        let ticket = m.state.new_piece(PieceKind::Item, "chess_item_2_02_e_a");
        let ticket_uid = ticket.uid;
        m.players[0].hand[0] = Some(ticket);
        // Two operators of the pool: every copy of the first already taken.
        let ids: Vec<String> = m
            .pool
            .entries()
            .filter(|(id, e)| e.left > 0 && !id.contains("_1_16_"))
            .map(|(id, _)| id.clone())
            .take(2)
            .collect();
        let (empty, ok) = (ids[0].clone(), ids[1].clone());
        let left = m.pool.left(&empty);
        m.pool.take(&empty, left, false);
        assert_eq!(m.pool.left(&empty), 0);
        m.players[0].shop.slots = vec![
            json!({"kind":"chess","id":empty,"basePrice":2,"frozen":false,"sold":false}),
            json!({"kind":"chess","id":ok,"basePrice":3,"frozen":false,"sold":false}),
        ];
        m.equip(0, ticket_uid, target, None).unwrap();
        let gained: Vec<_> = m.players[0]
            .all_chess()
            .iter()
            .map(|p| p.id.clone())
            .filter(|id| id != "chess_char_1_16_a")
            .collect();
        assert_eq!(gained, std::slice::from_ref(&ok), "seed {seed}");
        assert_eq!(
            m.players[0].shop.slots[0]["id"],
            json!(empty),
            "seed {seed}"
        );
        assert!(m.players[0].shop.slots[1].is_null(), "seed {seed}");
    }
}

// A pending reward only takes the place of the shop's goods. With the bench full the player deploys or sells a piece
// and then takes it, in the same rest.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_reward_on_a_full_bench_waits_for_room() {
    use crate::array;
    let gd = season();
    let mut m = game(gd.clone());
    m.state.phase = crate::match_state::Phase::Prep;
    m.players[0].ready = false;
    let ids: Vec<String> = m
        .pool
        .entries()
        .filter(|(id, e)| e.left > 3 && gd.tier_of(id) == 1)
        .map(|(id, _)| id.clone())
        .collect();
    for i in 0..m.players[0].hand.len() {
        let piece = chess(&mut m, &ids[i.max(1)]);
        m.players[0].hand[i] = Some(piece);
    }
    m.players[0].funds = 0.;
    assert!(m.push_reward_offer(0, "merge", None, Some(&ids[..2]), None, None));
    // Even the third copy of a pair on the bench needs a free slot.
    for idx in 0..2 {
        assert_eq!(m.pick_reward(0, idx).unwrap_err().0, "HAND_FULL");
    }

    let seen = crate::decision::view(&m, 0, crate::flow::phases::DecisionKind::Prep).unwrap();
    let me = &seen["observation"]["self"];
    assert_eq!(me["canArrange"], true);
    let deploy = array(&me["moves"])
        .iter()
        .find_map(|p| {
            let tiles = array(&me["deployMap"]).iter().zip(array(&p["mask"]));
            let (tile, mask) = tiles.into_iter().find(|(_, mask)| mask.as_u64() > Some(0))?;
            let dir = &me["directions"][mask.as_u64()?.trailing_zeros() as usize];
            Some(json!(["deploy", p["uid"], tile["row"], tile["col"], dir]))
        })
        .unwrap();
    let sell = array(&seen["legal"]).iter().find(|a| a[0] == "sell").unwrap().clone();
    for (action, board) in [(deploy, 1), (sell, 0)] {
        let mut m = m.clone();
        let raw = if board == 1 { m.plan_move(0, &action).unwrap().action() } else { action };
        m.step_preparation(0, &raw).unwrap();
        assert_eq!(m.players[0].board.len(), board);
        assert_eq!(m.players[0].offers.len(), 1, "the reward stays");
        m.step_preparation(0, &json!(["pickReward", 0])).unwrap();
        assert!(m.players[0].offers.is_empty());
    }
    // Left alone it is gone with the rest.
    m.end_player_prep(0);
    assert!(m.players[0].offers.is_empty());
}

// A queued item reward (精巧设计, 定向投放, ...) lapses unpicked at the end of the preparation in which
// the player can still act, as every queued reward does.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_item_reward_lapses_with_the_prep_it_can_be_picked_in() {
    let gd = season();
    for ready in [false, true] {
        let mut m = game(gd.clone());
        m.state.phase = crate::match_state::Phase::Prep;
        m.players[0].ready = ready;
        let item = m.roll_item_id(None, None, 1, 6, &[]).unwrap();
        assert!(m.push_item_offer(0, &[item], "item", None, None, None));
        // Another non-promotion reward (an operator pick from an item effect) lapses alike.
        let id = m
            .pool
            .entries()
            .find(|(_, e)| e.left > 0)
            .map(|(id, _)| id.clone())
            .unwrap();
        assert!(m.push_reward_offer(0, "item", None, Some(&[id]), None, None));
        m.end_player_prep(0);
        if ready {
            // Queued after Ready: shown in the next prep, gone after it.
            assert_eq!(m.players[0].offers.len(), 2, "kept for the next prep");
            m.players[0].ready = false;
            m.end_player_prep(0);
        }
        assert!(m.players[0].offers.is_empty(), "lapsed (ready {ready})");
    }
}

// The reward of a promotion (three copies merged into an elite) lapses at the end of the prep it came in if
// the player leaves it unpicked. One queued after Ready waits for the next prep and lapses at its end.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn offer_lapse_class_promotion_reward_does_not_outlive_its_prep() {
    let gd = season();
    let promote = |m: &mut Match| {
        let id = m
            .pool
            .entries()
            .find(|(id, e)| e.left >= 3 && gd.tier_of(id) == 1)
            .map(|(id, _)| id.clone())
            .unwrap();
        for _ in 0..3 {
            m.acquire_chess(0, &id, true, "test").unwrap();
        }
        let offers: Vec<_> = m.players[0]
            .offers
            .iter()
            .map(|o| o["source"].clone())
            .collect();
        assert_eq!(offers, [json!("merge")], "one promotion reward queued");
    };
    let mut m = game(gd.clone());
    m.state.static_inactive_bonds.clear();
    m.state.disabled_bonds.clear();
    m.state.phase = crate::match_state::Phase::Prep;
    m.players[0].ready = false;
    promote(&mut m);
    // An item offer lapses with its preparation too.
    let item = m.roll_item_id(None, None, 1, 6, &[]).unwrap();
    assert!(m.push_item_offer(0, &[item], "item", None, None, None));
    m.end_player_prep(0);
    let left: Vec<_> = m.players[0]
        .offers
        .iter()
        .map(|o| o["source"].clone())
        .collect();
    assert!(left.is_empty(), "both lapsed with their prep: {left:?}");
    // Queued after Ready: shown in the next prep, gone after it.
    let mut m = game(gd.clone());
    m.state.static_inactive_bonds.clear();
    m.state.disabled_bonds.clear();
    m.state.phase = crate::match_state::Phase::Prep;
    m.players[0].ready = true;
    promote(&mut m);
    m.end_player_prep(0);
    assert_eq!(m.players[0].offers.len(), 1, "kept for the next prep");
    m.players[0].ready = false;
    m.end_player_prep(0);
    assert!(m.players[0].offers.is_empty(), "lapsed after the next prep");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_treasure_survives_or_pays_once_across_help() {
    use crate::unite::UnitePlan;
    let gd = season();
    let mut m = game(gd);
    m.players[0].band_id = Some("band_treasure".into());
    m.players[0].lp = f64::from(m.gd.start_lp("band_treasure"));
    m.state.round = 1;
    m.sync_command(0);
    for id in 1..=3 {
        m.players[0]
            .command_marks
            .push(json!({"id":id,"enemyId":"enemy_9038_achest",
            "coin":1,"row":10,"col":id,"persistent":true,"round":1}));
    }
    m.state.last_results = vec![(
        "p".to_owned(),
        json!({"coins":7,"commandChests":[
        {"id":1,"alive":false},{"id":2,"alive":true,"paid":1},{"id":3,"alive":true,"paid":1}]}),
    )];
    let plan = UnitePlan {
        helpers: vec!["p".into()],
        leakers: vec![],
        leaked: vec![],
        not_reentered: Default::default(),
    };
    let field = m.unite_opts(&plan);
    let marks = field.players()[0]["commandMarks"].as_array().unwrap();
    assert_eq!(
        marks
            .iter()
            .map(|mark| mark["id"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [2, 3]
    );
    let help = json!({"perPlayer":{"p":{"coins":4,"commandChests":[
        {"id":2,"alive":false},{"id":3,"alive":true,"paid":1}]}}})
    .into();
    let before = m.players[0].pending_funds;
    m.settle(Some(&plan), Some(&help));
    // Five unrelated coins at home, three in help, and one surviving chest.
    assert_eq!(m.players[0].pending_funds - before, 9.);
    assert_eq!(m.players[0].command_marks.len(), 1);
    assert_eq!(m.players[0].command_marks[0]["id"], 3);
}

// An escaped summon uses the level’s summon entry.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn escaped_summons_come_back_on_their_own_row() {
    let gd = release().modes.get("mode_multi_normal").unwrap();
    let leak = |token: bool| json!({"enemyKey":"enemy_1007_slime","sourcePlayerId":"p","lpr":1,"isToken":token});
    let wave = crate::waves::build_unite_wave(&gd, &[leak(false), leak(true)], 1, 60.);
    let rows: Vec<_> = wave["spawns"].as_array().unwrap().iter().map(|s| (s["routeIndex"].as_i64(), s["time"].as_f64())).collect();
    assert_eq!(rows, [(Some(3), Some(3.)), (Some(6), Some(5.))]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_difficulty_and_encounters() {
    use crate::waves::{build_normal_wave, setup_match_waves};
    use simcore_model::rng::Rng;

    let raw = release().raw();
    let modes = &release().modes;
    for mode in [
        "mode_multi_normal",
        "mode_multi_abyss",
        "mode_single_14",
        "mode_single_15",
        "mode_single_20",
    ] {
        let gd = modes.get(mode).unwrap();
        let mut rng = Rng::new(1202);
        let setup = setup_match_waves(&gd, &mut rng);
        for round in [2, 3] {
            let wave = build_normal_wave(&gd, &mut rng, &setup, round);
            let scale = gd.enemy_scale(round);
            assert!(!wave.spawns.is_empty(), "{mode} round {round}");
            for spawn in &wave.spawns {
                let mods = &spawn["mods"];
                // Of these modes only co-op ultimate gives speed.
                let (speed, aspd) = match (mode, round) {
                    ("mode_multi_abyss", 2) => (1., 5.),
                    ("mode_multi_abyss", _) => (1.15, 10.),
                    _ => (1., 0.),
                };
                assert_eq!(mods["speedMul"], speed, "{mode} round {round} movement");
                assert_eq!(
                    mods["aspdAdd"].as_f64().unwrap_or(0.),
                    aspd,
                    "{mode} round {round} attack speed"
                );
                for key in ["hpMul", "atkMul"] {
                    assert_eq!(
                        mods[key].as_f64().unwrap(),
                        scale[key].as_f64().unwrap(),
                        "{mode} round {round} {key}"
                    );
                }
            }
        }
    }
    // Solo 1..19 use their own rows (9 equals co-op funny, 14 co-op normal); solo 20 has its own schedule.
    let s8 = modes.get("mode_single_8").unwrap();
    assert_eq!(
        s8.enemy_scale(10)["hpMul"].as_f64().unwrap(),
        s8.mode()["enemyScale"]["10"]["hp"].as_f64().unwrap()
    );
    let funny = modes.get("mode_multi_funny").unwrap();
    let normal = modes.get("mode_multi_normal").unwrap();
    for (solo_id, anchor) in [("mode_single_9", &funny), ("mode_single_14", &normal)] {
        let s = modes.get(solo_id).unwrap();
        for r in [1, 3, 10, 12] {
            for k in ["hpMul", "atkMul", "speedMul"] {
                let a = s.enemy_scale(r)[k].as_f64().unwrap();
                let b = anchor.enemy_scale(r)[k].as_f64().unwrap();
                assert!((a - b).abs() < 1e-5, "{solo_id} R{r} {k}: {a} vs {b}");
            }
        }
    }
    // Solo 20 adds aceffect_enemy_ 7, 7, -, 7, 2_3, 7, 11, -, 16, 38, 7, 2_3, 27, 27, 2 in rounds 1 to 15.
    // Per round: (hp, atk, supply-line hp) factors. Movement and attack speed do not change.
    let steps = [
        (1.2, 1.1, 1.),
        (1.2, 1.1, 1.),
        (1., 1., 1.),
        (1.2, 1.1, 1.),
        (1.2, 1., 1.2),
        (1.2, 1.1, 1.),
        (1.2, 1., 1.),
        (1., 1., 1.),
        (1.25, 1., 1.25),
        (1.25, 1.1, 1.25),
        (1.2, 1.1, 1.),
        (1.2, 1., 1.2),
        (1.15, 1.1, 1.),
        (1.15, 1.1, 1.),
        (1.08, 1., 1.08),
    ];
    let solo = modes.get("mode_single_20").unwrap();
    let (mut hp, mut atk, mut supply) = (1f64, 1f64, 1f64);
    let mut scales = Vec::new();
    for (r, (h, a, s)) in (1..=15).zip(steps) {
        (hp, atk, supply) = (hp * h, atk * a, supply * s);
        let sc = solo.enemy_scale(r);
        let got = |k: &str| sc[k].as_f64().unwrap_or(1.);
        for (k, want) in [("hpMul", hp), ("atkMul", atk), ("supplyHpMul", supply)] {
            assert!(
                (got(k) / want - 1.).abs() < 1e-6,
                "mode_single_20 R{r} {k}: {} vs {want}",
                got(k)
            );
        }
        assert_eq!(got("speedMul"), 1., "mode_single_20 R{r} speedMul");
        assert_eq!(
            sc["aspdAdd"].as_f64().unwrap_or(0.),
            0.,
            "mode_single_20 R{r} aspdAdd"
        );
        scales.push(sc);
    }
    // Cumulative factors, to three decimals.
    for (r, hp, atk, supply) in [
        (1, 1.2, 1.1, 1.),
        (5, 2.074, 1.331, 1.2),
        (10, 4.666, 1.611, 1.875),
        (15, 9.596, 2.144, 2.43),
    ] {
        let sc = &scales[r - 1];
        assert!((sc["hpMul"].as_f64().unwrap() - hp).abs() < 5e-4, "R{r} hp");
        assert!(
            (sc["atkMul"].as_f64().unwrap() - atk).abs() < 5e-4,
            "R{r} atk"
        );
        assert!(
            (sc["supplyHpMul"].as_f64().unwrap_or(1.) - supply).abs() < 5e-4,
            "R{r} supply"
        );
    }
    // Solo levels 15..19: (level, round, hp, atk, supply).
    for (level, r, hp, atk, supply) in [
        (15, 1, 0.8, 0.95, 1.0),
        (15, 5, 1.24416, 1.1495, 1.08),
        (15, 9, 2.089711, 1.267324, 1.259712),
        (15, 10, 2.256888, 1.267324, 1.360489),
        (15, 14, 3.899902, 1.855489, 1.360489),
        (15, 15, 4.211895, 1.855489, 1.469328),
        (16, 1, 0.8, 1.1, 1.0),
        (16, 5, 1.24416, 1.331, 1.08),
        (16, 9, 2.089711, 1.4641, 1.259712),
        (16, 10, 2.256888, 1.61051, 1.360489),
        (16, 14, 3.737406, 2.143589, 1.360489),
        (16, 15, 4.036399, 2.143589, 1.469328),
        (17, 1, 0.85, 1.1, 1.0),
        (17, 5, 1.3464, 1.331, 1.1),
        (17, 9, 2.408009, 1.4641, 1.4256),
        (17, 10, 2.64881, 1.61051, 1.56816),
        (17, 14, 4.605752, 2.143589, 1.56816),
        (17, 15, 4.974212, 2.143589, 1.693613),
        (18, 1, 0.9, 1.1, 1.0),
        (18, 5, 1.5552, 1.331, 1.2),
        (18, 9, 2.771366, 1.4641, 1.62),
        (18, 10, 3.048503, 1.61051, 1.62),
        (18, 14, 5.07027, 2.143589, 1.62),
        (18, 15, 5.475892, 2.143589, 1.7496),
        (19, 1, 1.2, 1.1, 1.0),
        (19, 5, 1.9008, 1.331, 1.1),
        (19, 9, 3.187071, 1.4641, 1.6038),
        (19, 10, 3.824486, 1.61051, 1.6038),
        (19, 14, 6.663784, 2.143589, 1.92456),
        (19, 15, 7.196886, 2.143589, 2.078525),
    ] {
        let sc = modes
            .get(&format!("mode_single_{level}"))
            .unwrap()
            .enemy_scale(r);
        for (k, want) in [("hpMul", hp), ("atkMul", atk), ("supplyHpMul", supply)] {
            let got = sc[k].as_f64().unwrap_or(1.);
            assert!(
                (got / want - 1.).abs() < 1e-6,
                "mode_single_{level} R{r} {k}: {got} vs {want}"
            );
        }
    }
    let ultimate = modes.get("mode_multi_abyss").unwrap();
    let bosses = raw["bosses"].as_object().unwrap();
    assert_eq!(bosses.len(), 16);
    for id in bosses.keys() {
        let base = solo.boss_pool_hp(id, Some(1.));
        assert!(
            (ultimate.boss_pool_hp(id, Some(1.)) - base * 1.5).abs() <= 0.5,
            "{id}"
        );
    }
    for id in ["act3autochess_m09", "act3autochess_m12"] {
        assert!(
            ultimate.mode()["stages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == id),
            "{id}"
        );
        assert_eq!(ultimate.stage(id).unwrap()["weight"], 10, "{id}");
    }
    for id in ["enemy_1104_lfkght_3", "enemy_1431_lrmzrd_2"] {
        assert_eq!(ultimate.factions()["entries"][id]["weight"], 0, "{id}");
    }
    // Co-op ultimate: health, attack, attack speed and movement of R1-R15, to two decimals.
    let guide = [
        (1.2, 1.1, 5., 1.),
        (1.44, 1.21, 5., 1.),
        (1.51, 1.21, 10., 1.15),
        (1.81, 1.33, 10., 1.15),
        (2.27, 1.33, 10., 1.15),
        (2.72, 1.46, 10., 1.15),
        (3.27, 1.54, 10., 1.15),
        (3.76, 1.61, 10., 1.15),
        (4.51, 1.61, 10., 1.15),
        (5.86, 1.69, 10., 1.15),
        (7.03, 1.86, 15., 1.15),
        (8.79, 1.86, 15., 1.15),
        (9.67, 1.96, 15., 1.15),
        (11.12, 2.15, 15., 1.15),
        (13.34, 2.15, 15., 1.15),
    ];
    for (r, (hp, atk, aspd, speed)) in (1..=15).zip(guide) {
        let sc = ultimate.enemy_scale(r);
        for (k, want) in [("hpMul", hp), ("atkMul", atk)] {
            let got = sc[k].as_f64().unwrap();
            assert!((got - want).abs() < 0.0051, "R{r} {k} {got} vs {want}");
        }
        assert_eq!(sc["aspdAdd"], aspd, "R{r} aspdAdd");
        assert_eq!(sc["speedMul"], speed, "R{r} speedMul");
    }
    let mut rng = Rng::new(2801);
    let setup = setup_match_waves(&ultimate, &mut rng);
    for round in [8, 12, 13] {
        let wave = build_normal_wave(&ultimate, &mut rng, &setup, round);
        let sc = ultimate.enemy_scale(round);
        assert!(!wave.spawns.is_empty(), "abyss R{round}");
        for spawn in &wave.spawns {
            let mods = &spawn["mods"];
            assert_eq!(mods["hpMul"], sc["hpMul"], "abyss R{round} hpMul");
            assert_eq!(mods["atkMul"], sc["atkMul"], "abyss R{round} atkMul");
            assert_eq!(mods["speedMul"], 1.15, "abyss R{round} speedMul");
            assert_eq!(mods["aspdAdd"], sc["aspdAdd"], "abyss R{round} aspdAdd");
        }
    }
    for boss_round in [14, 15] {
        let sc = ultimate.enemy_scale(boss_round);
        let boss_mods = crate::waves::round_mods(&sc, true);
        assert!(
            boss_mods.get("hpMul").is_none(),
            "boss R{boss_round} must not double-scale hpMul"
        );
        assert!(
            boss_mods.get("supplyHpMul").is_none(),
            "boss R{boss_round} must not double-scale supplyHpMul"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_v3_strategy_and_passbook_values() {
    // 耶拉 cannot be granted while her bond is banned.
    let gd = regulation_v3_meta_traits::season();
    assert_eq!(gd.start_lp("band_bonus"), 18);
    assert_eq!(gd.boss_pool_hp("boss_10", Some(1.)), 2_252_640.);

    let mut m = game(gd.clone());
    m.players[0].band_id = Some("band_iberia".into());
    m.players[0].bonds.clear();
    m.sync_command(0);
    let command = m.command_view(0);
    assert_eq!(command["effectId"], "aceffect_band_84");
    assert_eq!(command["type"], "ACTIVE");
    assert_eq!(command["baseCost"], 1);
    assert!(command["next"].is_null());

    for round in [3, 4, 6, 7, 9, 10, 12, 13] {
        let mut m = game(gd.clone());
        m.players[0].band_id = Some("band_kjerag2".into());
        m.state.round = round;
        m.sync_command(0);
        m.emit_effect(0, "onPrepStart", json!({"round": round}));
        let count = m.players[0]
            .all_chess()
            .into_iter()
            .filter(|piece| piece.id == "chess_char_3_08_a")
            .count();
        assert_eq!(count, usize::from([4, 7, 10, 13].contains(&round)));
    }

    for age in [0, 2] {
        let mut m = game(gd.clone());
        m.state.phase = crate::match_state::Phase::Prep;
        put_board(&mut m, &["chess_char_1_01_a"]);
        let target = m.players[0].board[0].1.uid;
        let passbook = m.state.new_piece(PieceKind::Item, "chess_item_3_15_e_a");
        let uid = passbook.uid;
        m.players[0].hand[0] = Some(passbook);
        for round in 2..(2 + age) {
            m.state.round = round;
            m.emit_effect(0, "onRoundStart", json!({"round": round}));
        }
        let before = m.players[0].funds;
        m.equip(0, uid, target, None).unwrap();
        assert_eq!(m.players[0].funds - before, 1. + f64::from(age));
        assert!(m.players[0].find(uid).is_none());
    }
}

mod medical_map;
mod solo_schedule;
