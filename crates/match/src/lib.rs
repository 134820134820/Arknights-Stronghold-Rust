//! Match rules of 卫戍协议.
//!
//! - Build a [match_state::Match] from a season mode's GameData, [match_state::MatchOptions] and one
//!   [player_state::Seat] per seat, and hand it to [flow::phases::Flow].
//! - [flow::phases::Flow::advance] stops at every [flow::phases::Boundary::Decision]. Give the seat only
//!   the observation and legal actions returned by [decision::view], then call [flow::phases::Flow::step]
//!   with that decision's ID and the action. Waiting never picks a card automatically. In preparation
//!   seats act one by one. An explicit end may give up rewards that lapse this round, but personal cards
//!   and command choices must be resolved first.
//! - [match_state::Match::plan_move] checks one deployment, withdrawal, swap or turn by the same rules as
//!   the movement masks in the observation.
//! - [match_state::Match::plan_layout] validates a complete board, summons included, on a copy and returns
//!   replayable [player::layout_moves::MoveStep]s. Use the latest decision ID for each step; preparation
//!   must still be ended explicitly afterwards.
//! - At Battle call [flow::phases::Flow::fight] with the pack of the same season; at Result read the
//!   settlement. To try a whole batch first, clone the entire Flow, which keeps the decision ID, events
//!   and random streams.
//!
//! To change a rule, start from the matching action in player/, the trigger order in [effects_meta] or the
//! phase changes in flow/, and check actions and visibility in [decision] as well.
//! Run the tests with cargo test -p simcore-match. Tests that need season data run with SIMCORE_DATA set
//! to the season root and -- --ignored appended.

mod band_command_effects;
pub mod band_commands;
pub mod board;
pub mod bonds_meta;
mod builtin_meta;
mod choices;
pub mod decision;
mod ducklord;
pub mod effects_meta;
pub mod fields;
mod final_assault;
pub mod flow {
    pub mod boss_rounds;
    mod combat;
    pub(crate) mod common;
    pub(crate) mod infra;
    pub mod phases;
    mod prep;
    pub(crate) mod settle;
    mod sp_draft;
    mod unite_phase;
}
pub use simcore_season::gamedata;
mod battle_input;
pub mod match_state;
pub mod player_state;
pub mod player {
    pub(crate) mod acquire;
    pub(crate) mod basics;
    pub(crate) mod commands;
    pub(crate) mod common;
    pub mod diy;
    pub(crate) mod economy;
    pub(crate) mod items;
    pub mod layout_moves;
    pub(crate) mod movement;
    pub mod pieces;
    pub mod placement;
    pub(crate) mod prep;
    pub(crate) mod round;
}
pub mod pool;
mod results;
#[cfg(test)]
mod rule_tests;
mod unite;
pub mod waves;

use simcore_model::rng::Rng;

use simcore_season::{array, entries, int, num, positive_int};

use simcore_model::json::{js_number as number, js_truthy as truthy};

fn pick<'a, T>(rng: &mut Rng, list: &'a [T]) -> Option<&'a T> {
    (!list.is_empty()).then(|| &list[(rng.draw() * list.len() as f64) as usize])
}

fn shuffle<T>(rng: &mut Rng, list: &mut [T]) {
    for i in (1..list.len()).rev() {
        list.swap(i, (rng.draw() * (i + 1) as f64) as usize);
    }
}

fn map_piece(ps: &player_state::PlayerState, uid: u64) -> Option<&player_state::Piece> {
    ps.piece_at(ps.find(uid)?)
}

#[cfg(test)]
mod truth_fix_tests {
    use crate::{
        decision,
        gamedata::GameData,
        match_state::{Match, MatchOptions, Phase},
        player_state::PieceKind,
    };
    use serde_json::{Value, json};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn test_season_raw() -> Value {
        json!({
            "config": {
                "season": "act3autochess",
                "economy": {"refreshPrice": 1, "sellPrice": {"1": 1, "2": 2, "3": 3, "4": 4, "5": 5, "6": 6}},
                "shop": {
                    "maxLevel": 6,
                    "slots": {"1": {"chess": 4, "item": 1}, "2": {"chess": 4, "item": 1}, "3": {"chess": 4, "item": 1}},
                    "upgradePrice": {"1": 4, "2": 6, "3": 8},
                    "tierOdds": {
                        "1": [100, 0, 0, 0, 0, 0],
                        "2": [60, 40, 0, 0, 0, 0],
                        "3": [40, 40, 20, 0, 0, 0]
                    }
                },
                "pool": {"copies": {"1": 20, "2": 20, "3": 20, "4": 20, "5": 20, "6": 20}, "goldenCopies": 3}
            },
            "chess": {
                "c_sarg_1_a": {"id": "c_sarg_1_a", "tier": 1, "visible": true, "isGolden": false, "goldenId": "c_sarg_1_b", "bonds": ["sargonShip"], "position": "MELEE", "equipSlots": 1},
                "c_sarg_1_b": {"id": "c_sarg_1_b", "tier": 1, "visible": false, "isGolden": true, "baseId": "c_sarg_1_a", "bonds": ["sargonShip"], "position": "MELEE", "equipSlots": 2},
                "c_sarg_2_a": {"id": "c_sarg_2_a", "tier": 1, "visible": true, "isGolden": false, "goldenId": "c_sarg_2_b", "bonds": ["sargonShip"], "position": "MELEE", "equipSlots": 1},
                "c_sarg_2_b": {"id": "c_sarg_2_b", "tier": 1, "visible": false, "isGolden": true, "baseId": "c_sarg_2_a", "bonds": ["sargonShip"], "position": "MELEE", "equipSlots": 2},
                "c_vic_1_a":  {"id": "c_vic_1_a",  "tier": 1, "visible": true, "isGolden": false, "goldenId": "c_vic_1_b",  "bonds": ["victoriaShip"], "position": "MELEE", "equipSlots": 1},
                "c_vic_1_b":  {"id": "c_vic_1_b",  "tier": 1, "visible": false, "isGolden": true, "baseId": "c_vic_1_a",  "bonds": ["victoriaShip"], "position": "MELEE", "equipSlots": 2},
                "c_vic_2_a":  {"id": "c_vic_2_a",  "tier": 2, "visible": true, "isGolden": false, "goldenId": "c_vic_2_b",  "bonds": ["victoriaShip"], "position": "MELEE", "equipSlots": 2},
                "c_vic_2_b":  {"id": "c_vic_2_b",  "tier": 2, "visible": false, "isGolden": true, "baseId": "c_vic_2_a",  "bonds": ["victoriaShip"], "position": "MELEE", "equipSlots": 2},
                "c_t3_a":     {"id": "c_t3_a",     "tier": 3, "visible": true, "isGolden": false, "goldenId": "c_t3_b",     "bonds": ["miraShip"], "position": "MELEE", "equipSlots": 2},
                "c_t3_b":     {"id": "c_t3_b",     "tier": 3, "visible": false, "isGolden": true, "baseId": "c_t3_a",     "bonds": ["miraShip"], "position": "MELEE", "equipSlots": 2},
                "c_t4_a":     {"id": "c_t4_a",     "tier": 4, "visible": true, "isGolden": false, "goldenId": "c_t4_b",     "bonds": ["miraShip"], "position": "MELEE", "equipSlots": 2},
                "c_t4_b":     {"id": "c_t4_b",     "tier": 4, "visible": false, "isGolden": true, "baseId": "c_t4_a",     "bonds": ["miraShip"], "position": "MELEE", "equipSlots": 2}
            },
            "bonds": {
                "sargonShip":   {"id": "sargonShip",   "isCore": true,  "thresholds": [3, 6], "countMode": "BOARD"},
                "victoriaShip": {"id": "victoriaShip", "isCore": true,  "thresholds": [3, 6], "countMode": "BOARD"},
                "miraShip":     {"id": "miraShip",     "isCore": false, "thresholds": [2],    "countMode": "BOARD_AND_DECK", "countsHand": true, "buffs": [{"key": "bond_layer_shop_same_tier", "bb": {"layer": 100}}]},
                "suntShip":     {"id": "suntShip",     "isCore": false, "thresholds": [2, 5], "countMode": "BOARD_ALL_CHESS", "countsGoldenOnly": true}
            },
            "items": {
                "chess_item_1_01_e_a": {"id": "chess_item_1_01_e_a", "tier": 1, "itemType": "EQUIP", "kind": "passive", "isGolden": false, "giveBondId": "victoriaShip", "desc": "普通维装"},
                "chess_item_5_02_e_a": {"id": "chess_item_5_02_e_a", "tier": 5, "itemType": "EQUIP", "kind": "consume_on_equip", "isGolden": false, "desc": "装备时目标干员和本装备销毁", "buffs": [{"key": "equip_destory_first_bond_char", "bb": {"count": 1}}]},
                "chess_item_5_04_e_a": {"id": "chess_item_5_04_e_a", "tier": 5, "itemType": "EQUIP", "kind": "consume_on_equip_or_delayed", "isGolden": false, "desc": "装备后下个回合开始时销毁", "buffs": [{"key": "equip_round_start_upgrade_char", "bb": {}}]},
                "chess_item_5_04_e_b": {"id": "chess_item_5_04_e_b", "tier": 5, "itemType": "EQUIP", "kind": "consume_on_equip_or_delayed", "isGolden": true,  "desc": "装备时销毁，立即晋升", "buffs": [{"key": "use_equip_upgrade_char", "bb": {}}]},
                "chess_item_6_03_e_a": {"id": "chess_item_6_03_e_a", "tier": 6, "itemType": "EQUIP", "kind": "passive", "isGolden": false, "canGiveBond": true, "desc": "同构体"},
                "chess_item_6_05_e_a": {"id": "chess_item_6_05_e_a", "tier": 6, "itemType": "EQUIP", "kind": "passive", "isGolden": true,  "desc": "六阶融合金装"}
            },
            "effects": {
                "eff_band14": {"id": "eff_band14", "buffs": [{"key": "auto_chess_battle_chess_upgrade", "bb": {}}]},
                "eff_band24": {"id": "eff_band24", "buffs": [{"key": "auto_chess_battle_give_all_equip", "bb": {}}]}
            },
            "bands": {
                "band_pepe": {
                    "id": "band_pepe", "sortId": 1, "inactiveModeIds": [],
                    "buffs": [{"key": "shop_up_bond_refresh_once", "bb": {"cnt": 0, "price": 0}, "bbStr": {"bond": "sargonShip", "lvlist": "2,4,6"}}],
                    "skills": [{"effectId": "aceffect_band_29", "type": "PASSIVE", "cost": 0, "unlockType": "band_skill_load", "unlockParam": [], "buffs": [{"key": "shop_up_bond_refresh_once", "bb": {"cnt": 0, "price": 0}, "bbStr": {"bond": "sargonShip", "lvlist": "2,4,6"}}]}]
                },
                "band_protect": {
                    "id": "band_protect", "sortId": 2, "inactiveModeIds": ["mode_single_20"],
                    "skills": [{"effectId": "aceffect_band_94", "type": "ACTIVE", "cost": 0, "availType": "ROUND_LIMIT", "availCount": 1, "buffs": [{"key": "skill_drop_hp_to_low_gain_coin", "bb": {}}]}]
                },
                "band_lethania": {
                    "id": "band_lethania", "sortId": 3, "inactiveModeIds": [],
                    "skills": [{"effectId": "aceffect_band_leth", "type": "ACTIVE", "cost": 2, "targetType": "NO_TARGET", "availType": "ALL_LIMIT", "availCount": 1, "buffs": [{"key": "skill_cost_grow_per_use", "bb": {"count": 1}}, {"key": "skill_gain_bond_char", "bb": {"count": 1}, "bbStr": {"bond": "sargonShip"}}]}]
                },
                "band_other": {
                    "id": "band_other", "sortId": 4, "inactiveModeIds": [],
                    "skills": [{"effectId": "aceffect_band_other", "type": "ACTIVE", "cost": 0, "unlockType": "band_skill_load", "unlockParam": [], "targetType": "NO_TARGET", "availType": "ROUND_LIMIT", "availCount": 1, "buffs": [{"key": "skill_gain_bond_char", "bb": {"count": 1}, "bbStr": {"bond": "sargonShip"}}]}]
                },
                "band_bonus": {
                    "id": "band_bonus", "sortId": 5, "inactiveModeIds": [],
                    "skills": [{"effectId": "aceffect_band_76", "type": "PASSIVE", "cost": 0, "buffs": [{"key": "promote_char_extra_award", "bb": {"n": 1, "count": 1}}]}]
                },
                "band_pudd": {
                    "id": "band_pudd", "sortId": 6, "inactiveModeIds": [],
                    "skills": [{"effectId": "aceffect_band_pudd", "type": "ACTIVE", "cost": 0, "targetFilterType": "EQUIP", "targetType": "SHOP_SLOT", "availType": "ROUND_LIMIT", "availCount": 1, "buffs": [{"key": "skill_mark_shop_equip_tag", "bb": {}, "bbStr": {"tag": "eff_band24"}}]}]
                },
                "band_support": {
                    "id": "band_support", "sortId": 7, "inactiveModeIds": [],
                    "skills": [{"effectId": "aceffect_band_74", "type": "ACTIVE", "cost": 0, "targetType": "NO_TARGET", "availType": "ROUND_LIMIT", "availCount": 3, "buffs": [{"key": "skill_refresh_shop_high_tier", "bb": {"count": 1, "lv_up": 1}}]}]
                },
                "band_random": {
                    "id": "band_random", "sortId": 8, "inactiveModeIds": [],
                    "buffs": [],
                    "skills": [{"effectId": "aceffect_band_72", "type": "PASSIVE", "cost": 0, "unlockType": "band_skill_load", "unlockParam": [], "buffs": []}]
                }
            }
        })
    }

    fn new_match(band_id: &str) -> Match {
        let gd = Arc::new(GameData::new(Arc::new(test_season_raw()), "mode_single_20"));
        let seat = serde_json::from_value(json!({"playerId": "p0", "seat": 0})).unwrap();
        let mut m = Match::new(
            gd,
            MatchOptions {
                seed: 42,
                ..MatchOptions::default()
            },
            vec![seat],
        )
        .unwrap();
        m.state.phase = Phase::Prep;
        m.state.round = 4;
        m.state.bond_choice = None;
        m.players[0].band_id = Some(band_id.into());
        m.sync_command(0);
        m
    }

    fn legal_actions(m: &Match) -> Vec<Value> {
        decision::view(m, 0, crate::flow::phases::DecisionKind::Prep).unwrap()["legal"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    #[test]
    fn pepe_special_refresh_follows_active_command_and_miracle_pity_runs_after_command_refresh() {
        let swap_cmd = |m: &mut Match, draft_id: &str, effect_id: &str| {
            m.players[0]
                .command_drafts
                .push(json!({"id": draft_id, "choiceId": "skill_change_1", "cards": [effect_id]}));
            m.pick_command_draft(0, draft_id, 0).expect("command swap");
        };

        // 1. Pepe earns 1 special refresh via level-up, swaps OUT -> no infinite 0-gold refresh
        let mut m = new_match("band_pepe");
        m.players[0].funds = 20.0;
        m.players[0].shop.level = 1;
        m.level_up(0).expect("level up to 2");
        assert_eq!(m.players[0].counters["band:pepe:special"].as_f64(), Some(1.0));
        swap_cmd(&mut m, "d_out", "aceffect_band_other");

        m.players[0].funds = 0.0;
        m.players[0].shop.free_refreshes = 0;
        assert!(!legal_actions(&m).iter().any(|a| a == &json!(["refresh"])));
        assert!(m.refresh(0).is_err());

        m.players[0].funds = 3.0;
        m.refresh(0).expect("normal paid refresh while swapped out");
        assert_eq!(m.players[0].funds, 2.0);
        assert_eq!(m.players[0].counters["band:pepe:special"].as_f64(), Some(1.0));

        // 2. Swap BACK to Pepe -> 0-gold special refresh restored, preserves normal ticket, decrements once
        swap_cmd(&mut m, "d_back", "aceffect_band_29");
        m.players[0].funds = 0.0;
        m.players[0].shop.free_refreshes = 1;
        assert!(legal_actions(&m).iter().any(|a| a == &json!(["refresh"])));
        m.refresh(0).expect("pepe special refresh");
        assert_eq!(m.players[0].funds, 0.0);
        assert_eq!(m.players[0].shop.free_refreshes, 1);
        assert_eq!(m.players[0].counters["band:pepe:special"].as_f64(), Some(0.0));
        m.refresh(0).expect("next refresh spends normal ticket");
        assert_eq!(m.players[0].shop.free_refreshes, 0);

        // 3. Start as band_random, swap IN to Pepe -> level-up grants 0-gold special refresh
        let mut mr = new_match("band_random");
        swap_cmd(&mut mr, "d_in", "aceffect_band_29");
        mr.players[0].funds = 20.0;
        mr.players[0].shop.level = 1;
        mr.level_up(0).expect("swapped-in Pepe level up");
        mr.players[0].funds = 0.0;
        mr.players[0].shop.free_refreshes = 0;
        assert!(legal_actions(&mr).iter().any(|a| a == &json!(["refresh"])));
        mr.players[0].shop.free_refreshes = 1;
        mr.refresh(0).expect("swapped-in Pepe special refresh");
        assert_eq!(mr.players[0].shop.free_refreshes, 1);
        assert_eq!(mr.players[0].counters["band:pepe:special"].as_f64(), Some(0.0));

        // 4. Miracle 100-layer same-tier pity runs after command refresh while protecting slot 0
        let mut m2 = new_match("band_support");
        m2.players[0].shop.level = 3;
        m2.players[0].layers.insert("miraShip".into(), 100.0);
        let p1 = m2.state.new_piece(PieceKind::Chess, "c_t3_a");
        let p2 = m2.state.new_piece(PieceKind::Chess, "c_t4_a");
        m2.players[0].hand[0] = Some(p1);
        m2.players[0].hand[1] = Some(p2);
        m2.recompute_player(0);
        m2.use_command(0, "aceffect_band_74", &json!({})).expect("command refresh");
        let chess_tiers: Vec<i32> = m2.players[0]
            .shop
            .slots
            .iter()
            .filter(|s| s["kind"] == "chess")
            .filter_map(|s| s["id"].as_str().map(|id| m2.gd.tier_of(id)))
            .collect();
        assert_eq!(chess_tiers[0], 4);
        assert!(chess_tiers.iter().any(|&t| t == 3));
    }

    #[test]
    fn command_draft_excludes_inactive_modes_and_preserves_records_across_swaps() {
        let mut m = new_match("band_other");
        assert!(m.open_skill_change_draft(0, "skill_change_1"));
        let cards = m.players[0].command_drafts[0]["cards"].as_array().unwrap();
        assert!(!cards.iter().any(|c| c == "aceffect_band_94"));

        let mut m2 = new_match("band_lethania");
        m2.players[0].funds = 20.0;
        m2.use_command(0, "aceffect_band_leth", &json!({})).expect("use once");
        m2.players[0].command_drafts.push(json!({"id": "d1", "choiceId": "skill_change_2", "cards": ["aceffect_band_other"]}));
        m2.pick_command_draft(0, "d1", 0).expect("swap out");
        m2.state.round = 5;
        m2.players[0].command_drafts.push(json!({"id": "d2", "choiceId": "skill_change_2", "cards": ["aceffect_band_leth"]}));
        m2.pick_command_draft(0, "d2", 0).expect("swap back");
        let rec = &m2.players[0].command["records"]["aceffect_band_leth"];
        assert_eq!(rec["totalUsed"].as_f64(), Some(1.0));
        assert_eq!(rec["currentCost"].as_f64(), Some(3.0));
        assert_eq!(rec["used"].as_f64(), Some(0.0));
    }

    #[test]
    fn promote_returns_items_triggers_duet_pudding_filters_by_kind_and_battle_input_recomputes_bonds() {
        // Golden projection on full-slot unit preserves/returns ALL worn items & triggers Duet reward
        let mut m = new_match("band_bonus");
        let mut unit = m.state.new_piece(PieceKind::Chess, "c_vic_1_a");
        let unit_uid = unit.uid;
        let old_item_1 = m.state.new_piece(PieceKind::Item, "chess_item_1_01_e_a");
        let old_item_2 = m.state.new_piece(PieceKind::Item, "chess_item_6_05_e_a");
        let old_item_1_uid = old_item_1.uid;
        let old_item_2_uid = old_item_2.uid;
        unit.items = Some(vec![old_item_1, old_item_2]);
        m.players[0].set_board("2,3".into(), unit);
        let proj = m.state.new_piece(PieceKind::Item, "chess_item_5_04_e_b");
        let proj_uid = proj.uid;
        m.players[0].hand[0] = Some(proj);

        m.equip(0, proj_uid, unit_uid, Some(old_item_1_uid)).expect("golden projection");
        let promoted = m.players[0].board.iter().find(|(_, p)| p.uid == unit_uid).map(|(_, p)| p).unwrap();
        assert_eq!(promoted.id, "c_vic_1_b");
        assert!(promoted.items.as_deref().unwrap_or_default().is_empty());
        assert!(m.players[0].visible_temp().iter().flatten().any(|p| p.uid == old_item_1_uid));
        assert!(m.players[0].visible_temp().iter().flatten().any(|p| p.uid == old_item_2_uid));
        assert_eq!(m.players[0].offers.len(), 1);

        // Pudding filters by kind + isGolden (excludes Beacon 5_02 & golden 5_04_e_b, keeps white 5_04_e_a & normal)
        let mut mp = new_match("band_pudd");
        mp.players[0].shop.slots = vec![
            json!({"kind": "item", "id": "chess_item_5_02_e_a", "sold": false}),
            json!({"kind": "item", "id": "chess_item_5_04_e_b", "sold": false}),
            json!({"kind": "item", "id": "chess_item_5_04_e_a", "sold": false}),
            json!({"kind": "item", "id": "chess_item_1_01_e_a", "sold": false}),
        ];
        let skill = crate::band_commands::command_skill(&mp.gd, &mp.players[0]).unwrap();
        let targets: Vec<i64> = mp
            .command_targets(0, skill)
            .iter()
            .filter_map(|t| t["slot"].as_i64())
            .collect();
        assert_eq!(targets, vec![2, 3]);

        // Battle input recomputes temp bonds (eff_band14 + eff_band24) & forwards goldenItems without mutating prep bonds
        let mut mb = new_match("band_other");
        let mut u_vic1 = mb.state.new_piece(PieceKind::Chess, "c_vic_1_b");
        u_vic1.items = Some(vec![mb.state.new_piece(PieceKind::Item, "chess_item_6_05_e_a")]);
        let u_vic2 = mb.state.new_piece(PieceKind::Chess, "c_vic_2_a");
        let u_vic2_uid = u_vic2.uid;
        let mut u_sarg = mb.state.new_piece(PieceKind::Chess, "c_sarg_1_a");
        u_sarg.items = Some(vec![mb.state.new_piece(PieceKind::Item, "chess_item_6_03_e_a")]);
        mb.players[0].set_board("2,2".into(), u_vic1);
        mb.players[0].set_board("2,3".into(), u_vic2);
        mb.players[0].set_board("2,4".into(), u_sarg);
        mb.recompute_player(0);
        assert!(!mb.players[0].bonds["suntShip"].active);
        assert!(!mb.players[0].bonds["victoriaShip"].active);

        mb.players[0].command_marks.push(json!({"uid": u_vic2_uid, "tag": "eff_band14", "round": 4}));
        mb.players[0].command_marks.push(json!({"tag": "eff_band24", "itemId": "chess_item_1_01_e_a", "round": 4}));
        let bi = mb.current_battle_input(0, "L", 0, &BTreeMap::new(), false);
        assert_eq!(bi["bonds"]["suntShip"]["active"], json!(true));
        assert_eq!(bi["bonds"]["suntShip"]["count"], json!(2));
        assert_eq!(bi["bonds"]["victoriaShip"]["active"], json!(true));
        assert_eq!(bi["bonds"]["victoriaShip"]["count"], json!(3));
        assert!(bi["goldenItems"].as_array().unwrap().contains(&json!("chess_item_6_05_e_a")));
        assert!(!mb.players[0].bonds["suntShip"].active);
        assert!(!mb.players[0].bonds["victoriaShip"].active);

        // Beacon prefers non-self unit of the same bond
        let mut m_beacon = new_match("band_other");
        let target = m_beacon.state.new_piece(PieceKind::Chess, "c_sarg_1_a");
        let target_uid = target.uid;
        m_beacon.players[0].set_board("2,2".into(), target);
        let beacon = m_beacon.state.new_piece(PieceKind::Item, "chess_item_5_02_e_a");
        let beacon_uid = beacon.uid;
        m_beacon.players[0].hand[0] = Some(beacon);
        m_beacon.equip(0, beacon_uid, target_uid, None).expect("beacon equip");
        assert!(
            m_beacon.players[0].hand.iter().flatten().any(|p| p.id == "c_sarg_2_a"),
            "Beacon should prefer rolling a different unit of the same bond (hand={:?}, board={:?})",
            m_beacon.players[0].hand.iter().flatten().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            m_beacon.players[0].board.iter().map(|(_, p)| p.id.as_str()).collect::<Vec<_>>()
        );
    }
}
