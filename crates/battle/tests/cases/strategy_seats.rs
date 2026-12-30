//! Regulation strategy runes are scoped to the participating owner's field roster.
use serde_json::{Value, json};
use simcore::{pack::Pack, spec_check};
use simcore_engine::engine::{Actor, Battle, Buff};
use simcore_model::combat::DamageType;

use crate::support::{self, registry};

fn field(pack: &Pack, band: &str, owner: usize) -> Battle {
    let spec = &mut crate::base_spec();
    let base = spec["players"][0].clone();
    let mut players = Vec::new();
    for seat in 0..2 {
        let mut player = base.clone();
        player["playerId"] = json!(format!("p{seat}"));
        player["seat"] = json!(seat);
        player["colOffset"] = json!(seat * 8);
        let count = if seat == owner { 2 } else { 1 };
        player["units"] = json!(
            (0..count)
                .map(|i| {
                    let mut unit = base["units"][0].clone();
                    unit["uid"] = json!(seat * 10 + i + 1);
                    unit["chessId"] = json!("chess_char_1_03_b");
                    unit["row"] = json!(10 + i);
                    unit.as_object_mut().unwrap().remove("skillIndex");
                    unit
                })
                .collect::<Vec<_>>()
        );
        if seat == owner {
            player["bandId"] = json!(band);
        }
        let active = json!({"active":true,"tier":1,"count":3,"layers":0});
        if band == "band_clementia" {
            player["bonds"]["egirShip"] = active;
        } else if band == "band_amiya" && seat == owner {
            player["bonds"]["yanShip"] = active.clone();
            player["bonds"]["ursusShip"] = active.clone();
            player["bonds"]["deputShip"] = active;
        }
        players.push(player);
    }
    spec["kind"] = json!("unite");
    spec["fieldId"] = json!("u");
    spec["rect"]["c1"] = json!(20);
    spec["players"] = Value::Array(players);
    spec["flags"]["layerGainsEnabled"] = json!(false);
    // Help rounds forbid layer gains. A shared leader field exposes Clementia's recipient.
    if band == "band_clementia" {
        spec["kind"] = json!("boss");
        spec["fieldId"] = json!("b1");
        spec["round"] = json!(14);
        spec["rect"] = json!({"r0":0,"r1":5,"c0":0,"c1":20});
        spec["waveId"] = json!("act3autochess_h07_10");
        spec["bossId"] = json!("boss_13");
        spec["boss"] = json!({"poolHp":1e9,"poolMax":1e9});
        spec["spawns"] = json!([]);
        spec["routes"] = json!([]);
        spec["flags"]["layerGainsEnabled"] = json!(true);
    }
    let input = spec_check::decode(spec).unwrap();
    let data = pack.resolve_input(&input).unwrap();
    let mut battle = Battle::from_input(registry::CONTENT, &input, &data, pack.shared_effects()).unwrap();
    battle.advance_tick();
    assert_eq!(battle.fault(), None);
    battle
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shared_bounty_follows_the_killing_piece_or_the_enemy_tile() {
    for (killer, payee) in [(None, "right"), (Some(0), "left")] {
        let mut b = crate::operator_field::scenario("chess_char_1_10_a", 0, 1, None, 30, |spec| {
            spec["kind"] = json!("unite");
            spec["fieldId"] = json!("u");
            spec["rect"]["c1"] = json!(20);
            spec["flags"]["layerGainsEnabled"] = json!(false);
            spec["players"][0]["playerId"] = json!("left");
            let mut right = spec["players"][0].clone();
            right["playerId"] = json!("right");
            right["seat"] = json!(1);
            right["colOffset"] = json!(8);
            right["units"] = json!([]);
            spec["players"].as_array_mut().unwrap().push(right);
            spec["spawns"][0]["ownerPlayerId"] = json!("left");
            spec["spawns"][0]["bounty"] = json!({"coins": 3, "ownerPlayerId": "left"});
        });
        let e = crate::operator_field::enemy(&b);
        b.reposition_enemy(e, (12., 9.));
        b.lose_hp(e, 1e7, killer, &[]);
        b.force_end("end");
        let result = b.result.as_ref().unwrap();
        assert_eq!(result["perPlayer"][payee]["coins"], 3., "{result}");
    }
}

fn strategy<'a>(actor: &'a Actor, band: &str) -> Option<&'a Buff> {
    let key = if band == "band_weakness" {
        "band:band_weakness:attributes".to_owned()
    } else {
        format!("band:{band}")
    };
    actor.buffs().iter().find(|buff| buff.key == key)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn regulation_strategy_runes_stay_with_their_seat_on_a_shared_field() {
    let pack = support::pack();
    assert_eq!(pack.version(), "act3autochess@V3_1_1");
    for owner in 0..2 {
        let ally = 1 - owner;
        for band in [
            "band_emperor",
            "band_qalaisa",
            "band_weakness",
            "band_ioleta",
            "band_amiya",
            "band_clementia",
        ] {
            let mut battle = field(pack, band, owner);
            let own: Vec<_> = battle.player_effect_roster(owner).1.collect();
            let other = battle.player_effect_roster(ally).1.start;
            assert!(own.iter().all(|&i| battle.actors()[i].is_alive()), "{band}");
            assert!(battle.actors()[other].is_alive(), "{band}");
            if band == "band_weakness" {
                for i in own.iter().copied().chain([other]) {
                    assert_eq!(battle.unit_hit_modifiers(i).weak_damage, i != other);
                }
            }
            let layers_before =
                [owner, ally].map(|seat| battle.field_effects(seat).layers.fixed("egirShip"));
            if matches!(band, "band_qalaisa" | "band_clementia") {
                let hp = battle.actors()[own[0]].hp();
                battle.deal_damage(
                    own[0],
                    crate::support::ordinary_damage(Some(other), DamageType::True, hp + 1.),
                );
                assert!(!battle.actors()[own[0]].is_alive(), "{band}");
            }
            if band == "band_clementia" {
                let after =
                    [owner, ally].map(|seat| battle.field_effects(seat).layers.fixed("egirShip"));
                let tier = f64::from(battle.unit_tier(own[0]));
                assert_eq!(
                    [after[0] - layers_before[0], after[1] - layers_before[1]],
                    [tier, 0.]
                );
            } else {
                let buff = strategy(&battle.actors()[own[1]], band).expect(band);
                assert!(strategy(&battle.actors()[other], band).is_none(), "{band}");
                if matches!(band, "band_ioleta" | "band_amiya") {
                    assert_eq!(buff.mods()["atkPct"], 0.2, "{band}");
                }
            }
        }
    }
}

/// The trait of chess_char_6_05 calls 杰克 (raidShip) in from the bench when its carrier falls, and his own trait turns
/// his damage into weakness damage, as chess_item_5_01 does for the carrier. The seat they belong to does not matter.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn weakness_gear_and_a_bench_arrival_work_from_either_seat() {
    let pack = support::pack();
    for owner in 0..2 {
        let spec = &mut crate::base_spec();
        let base = spec["players"][0].clone();
        spec["players"] = (0..2)
            .map(|seat| {
                let items: &[&str] = if seat == owner {
                    &["chess_item_5_01_e_a"]
                } else {
                    &[]
                };
                let mut player = base.clone();
                player["playerId"] = json!(format!("p{seat}"));
                player["seat"] = json!(seat);
                player["colOffset"] = json!(seat * 8);
                player["bonds"] = json!({});
                player["units"] = json!([{
                    "uid":seat * 10 + 1,"kind":"chess","chessId":"chess_char_6_05_a",
                    "row":10,"col":5,"dir":"RIGHT","items":items
                }]);
                if seat == owner {
                    player["bench"] = json!([{
                        "uid":99,"kind":"chess","chessId":"chess_char_1_12_a","dir":"RIGHT","items":[],
                        "skillIndex":0,"potential":1,"cultivate":1,"idx":0,"bonds":["raidShip"]
                    }]);
                }
                player
            })
            .collect();
        spec["kind"] = json!("unite");
        spec["fieldId"] = json!("u");
        spec["rect"]["c1"] = json!(20);
        spec["flags"] =
            json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":false});
        spec["routes"] =
            json!([{"motion":"WALK","start":[12,9],"end":[12,2],"checkpoints":[["WAIT",1000]]}]);
        spec["spawns"] =
            json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
        spec["enemyOverrides"] = json!({
            "enemy_1007_slime":{"stats":{"atk":0,"maxHp":1000000,"def":1000}}
        });
        let input = spec_check::decode(spec).unwrap();
        let data = pack.resolve_input(&input).unwrap();
        let mut battle =
            Battle::from_input(registry::CONTENT, &input, &data, pack.shared_effects()).unwrap();
        let slime = |b: &Battle| {
            b.actors()
                .iter()
                .position(|a| a.key() == "enemy_1007_slime" && a.is_alive())
        };
        let carrier = battle.player_effect_roster(owner).1.start;
        while slime(&battle).is_none() || !battle.actors()[carrier].is_alive() {
            battle.advance_tick();
            assert!(battle.time() < 5.);
        }
        let enemy = slime(&battle).unwrap();
        // 1000 defence blocks most of a physical hit; Arts meets no resistance.
        let strike = |battle: &mut Battle, source| {
            let before = battle.actors()[enemy].hp();
            battle.deal_damage(
                enemy,
                crate::support::ordinary_damage(Some(source), DamageType::Phys, 1000.),
            );
            before - battle.actors()[enemy].hp()
        };
        let other = battle.player_effect_roster(1 - owner).1.start;
        assert_eq!(strike(&mut battle, carrier), 1000., "seat {owner}");
        assert!(strike(&mut battle, other) < 1000., "seat {owner}");
        battle.deal_damage(
            carrier,
            crate::support::ordinary_damage(Some(enemy), DamageType::True, 1e8),
        );
        let jackie = battle
            .actors()
            .iter()
            .position(|a| *a.uid() == json!(99) && a.is_alive())
            .expect("the bench piece came in");
        assert_eq!(battle.field_slot(jackie), owner);
        assert_eq!(strike(&mut battle, jackie), 1000., "seat {owner}");
        assert_eq!(battle.fault(), None);
    }
}
