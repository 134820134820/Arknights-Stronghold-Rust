use super::band_map_effects::{MEDICAL, built, field, player as medic_player};
use crate::support;

use serde_json::json;
use simcore::pack::Pack;
use simcore_engine::engine::{Battle, SkillActivation, SpGainOptions, SpSource};
use simcore_model::combat::DamageType;

const SKADI: &str = "chess_char_3_11_a"; // 斯卡蒂
const CARRIER: &str = "chess_char_3_20_a"; // garrison_223_a / 224_a: on its death a kazimierzShip bench piece takes over
const GHOST: &str = "chess_char_1_03_a"; // 幽灵鲨, an abyssal hunter

fn battle(pack: &Pack) -> Battle {
    let mut spec = crate::base_spec();
    spec["players"][0]["units"] = json!([
        {"uid":1,"kind":"chess","chessId":SKADI,"row":10,"col":5,"dir":"RIGHT","items":[]},
        {"uid":2,"kind":"chess","chessId":CARRIER,"row":10,"col":7,"dir":"RIGHT","items":[]}
    ]);
    // The bench input's bonds decide who may answer the carrier's kazimierzShip switch.
    spec["players"][0]["bench"] = json!([
        {"uid":9,"kind":"chess","chessId":GHOST,"dir":"RIGHT","items":[],"skillIndex":0,"potential":1,
         "cultivate":1,"idx":0,"bonds":["kazimierzShip","egirShip","indomShip"]}
    ]);
    spec["players"][0]["bonds"] =
        json!({"kazimierzShip": {"active": true, "tier": 1, "count": 3, "layers": 0}});
    spec["flags"] =
        json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":0,"layerGainsEnabled":false});
    spec["routes"] =
        json!([{"motion":"WALK","start":[12,9],"end":[12,2],"checkpoints":[["WAIT",1000]]}]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":"enemy_1007_slime","count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":1000000}}});
    let mut data = pack.resolve(&spec).unwrap();
    data["effect"] = pack.effects().clone();
    data["cells"] = json!(vec![87; 19 * 21]);
    support::build(&spec, &data).unwrap()
}

fn predator(b: &Battle, i: usize) -> bool {
    b.actors()[i]
        .buffs()
        .iter()
        .any(|buff| buff.key == "talent:skadi_predator")
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_bench_hunter_that_joins_mid_battle_takes_skadis_predator_talent() {
    let pack = support::pack();
    let mut b = battle(pack);
    let slime = |b: &Battle| {
        b.actors()
            .iter()
            .position(|a| a.key() == "enemy_1007_slime" && a.alive)
    };
    while slime(&b).is_none() || !b.actors()[0].alive || !b.actors()[1].alive {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    assert!(predator(&b, 0));
    assert!(!predator(&b, 1));
    let enemy = slime(&b).unwrap();
    b.deal_damage(1, crate::support::ordinary_damage(Some(enemy), DamageType::True, 1e8));
    assert!(!b.actors()[1].alive);
    let ghost = (0..b.actors().len())
        .find(|&i| {
            !b.actors()[i].is_enemy() && b.actors()[i].alive && *b.actors()[i].uid() == json!(9)
        })
        .expect("the bench hunter came in");
    assert!(predator(&b, ghost));
}

/// 幽灵鲨 and 流星 on the board with `hand` in the hand: the attack speed and attack each gains over an empty hand.
fn gains(hand: &[&str]) -> [(f64, f64); 2] {
    let read = |hand: &[&str]| {
        let mut spec = crate::base_spec();
        let piece = |uid: usize, id: &str| json!({"uid":uid,"kind":"chess","chessId":id,"dir":"RIGHT","items":[]});
        let mut units = [piece(1, GHOST), piece(2, "chess_char_1_17_a")];
        for (i, unit) in units.iter_mut().enumerate() {
            unit["row"] = json!(10);
            unit["col"] = json!(5 + i);
        }
        spec["players"][0]["units"] = json!(units);
        spec["players"][0]["bonds"] = json!({});
        spec["players"][0]["bench"] = hand
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let mut row = piece(10 + i, id);
                row["idx"] = json!(i);
                row["bonds"] = json!(["egirShip"]);
                row
            })
            .collect();
        let mut data = support::pack().resolve(&spec).unwrap();
        data["effect"] = support::pack().effects().clone();
        let b = support::build(&spec, &data).unwrap();
        [0, 1].map(|i| {
            let mods = |name: &str| {
                b.actors()[i].buffs().iter().filter_map(|f| f.mods()[name].as_f64()).sum::<f64>()
            };
            (mods("aspd"), mods("atkPct"))
        })
    };
    let (base, held) = (read(&[]), read(hand));
    [0, 1].map(|i| (held[i].0 - base[i].0, held[i].1 - base[i].1))
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_deck_talent_works_from_the_hand() {
    const CUTTLE: &str = "chess_char_2_23_a";
    let [(one, _), other] = gains(&[CUTTLE]);
    assert!(one > 0.);
    assert_eq!(other, (0., 0.));
    // Each 安哲拉 gives her own copy; of two 斯卡蒂 one counts.
    assert_eq!(gains(&[CUTTLE, CUTTLE])[0].0, 2. * one);
    let [(_, attack), other] = gains(&[SKADI]);
    assert!(attack > 0.);
    assert_eq!(other, (0., 0.));
    assert_eq!(gains(&[SKADI, SKADI])[0].1, attack);
}

/// `board` on the field and `hand` in the hand, by chess id or, on a free pick with a module, by
/// character id, as the last of the board lands.
fn scene(board: &[&str], hand: &[&str]) -> Battle {
    let piece = |uid: usize, id: &str| {
        let mut row = json!({"uid":uid,"kind":"chess","chessId":id,"dir":"RIGHT","items":[]});
        if id.starts_with("char_") {
            row["chessId"] = json!("chess_char_6_diy1_b");
            let module = if id == "char_197_poca" { 3 } else { 2 };
            row["diy"] = json!({"charId":id,"skillIndex":0,
                "uniEquipId":format!("uniequip_00{module}_{}", id.rsplit('_').next().unwrap())});
        }
        row
    };
    let mut spec = crate::base_spec();
    let side = &mut spec["players"][0];
    side["bonds"] = json!({});
    side["units"] = board
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut row = piece(1 + i, id);
            row["row"] = json!(10);
            row["col"] = json!(4 + i);
            row
        })
        .collect();
    side["bench"] = hand
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let mut row = piece(20 + i, id);
            row["idx"] = json!(i);
            row["bonds"] = json!(["egirShip"]);
            row
        })
        .collect();
    spec["flags"] = json!({"dpInit":100,"dpMax":100,"dpPerSec":0,"leadIn":3,"layerGainsEnabled":false});
    let mut data = support::pack().resolve(&spec).unwrap();
    data["effect"] = support::pack().effects().clone();
    data["cells"] = json!(vec![87; 19 * 21]);
    let mut b = support::build(&spec, &data).unwrap();
    while !b.actors()[..board.len()].iter().all(|a| a.is_entering()) {
        support::step(&mut b).unwrap();
        assert!(b.time() < 5.);
    }
    b
}

/// The SP each of `board` has gained over an empty hand once it has landed.
fn extra_points(board: &[&str], hand: &[&str]) -> Vec<f64> {
    let [with, without] = [hand, &[]].map(|hand| scene(board, hand));
    (0..board.len())
        .map(|i| (with.actors()[i].skill_points() - without.actors()[i].skill_points()).round())
        .collect()
}

const STUDENT: &str = "chess_char_1_16_a"; // 烈夏, a student of 乌萨斯学生自治团
const VANGUARD: &str = "chess_char_3_13_a"; // 忍冬, of Siracusa

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bagpipe_in_the_hand_gives_vanguards_their_opening_points() {
    let board = [GHOST, VANGUARD, "chess_char_1_04_a"];
    assert_eq!(extra_points(&board, &["char_222_bpipe"]), [0., 8., 8.]);
    assert_eq!(extra_points(&board, &["char_222_bpipe"; 2]), [0., 8., 8.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lappland_in_the_hand_gives_siracusans_points_and_attack_speed() {
    const LAPPLAND: &str = "chess_char_6_06_a";
    let board = [GHOST, VANGUARD];
    assert_eq!(extra_points(&board, &[LAPPLAND]), [0., 6.]);
    assert_eq!(extra_points(&board, &[LAPPLAND; 2]), [0., 6.]);
    let speed = |hand: &[&str]| {
        let mut b = scene(&board, hand);
        let honor = |b: &Battle| b.actors()[1].buffs().iter().any(|f| f.key == "whitw2:honor");
        assert!(!honor(&b));
        b.gain_skill_points(1, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        while b.actors()[1].skill_casts() == 0 {
            b.activate_ready_skill(1, SkillActivation::Explicit);
            support::step(&mut b).unwrap();
            assert!(b.time() < 10.);
        }
        honor(&b)
    };
    assert!(speed(&[LAPPLAND]));
    assert!(!speed(&[]));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn muelsyse_cuts_every_rhine_card_alike_from_the_hand_or_the_board() {
    const MUELSYSE: &str = "chess_char_6_19_a";
    let board = [GHOST, "chess_char_2_22_a", "chess_char_5_17_a"]; // 星源 and 塞雷娅, of Rhine Lab
    let costs = |last: &str, hand: &[&str]| {
        let b = scene(&[board[0], board[1], board[2], last], hand);
        [0, 1, 2].map(|i| b.actors()[i].redeployment_cost())
    };
    let [ghost, astgen, saria] = costs(VANGUARD, &[]);
    assert_eq!(costs(VANGUARD, &[MUELSYSE]), [ghost, astgen - 2., saria - 2.]);
    assert_eq!(costs(MUELSYSE, &[]), [ghost, astgen - 2., saria - 2.]);
    assert_eq!(costs(MUELSYSE, &[MUELSYSE]), [ghost, astgen - 2., saria - 2.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosa_with_her_module_in_the_hand_counts_the_students_using_a_skill() {
    let drive = |hand: &[&str]| {
        let mut b = scene(&[GHOST, STUDENT, STUDENT], hand);
        b.gain_skill_points(1, 1000., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        while !b.actors()[1].active {
            b.activate_ready_skill(1, SkillActivation::Explicit);
            support::step(&mut b).unwrap();
            assert!(b.time() < 10.);
        }
        assert!(b.actors()[2].buff("talent:poca:studentSkills").is_none());
        if !hand.is_empty() {
            assert!(b.actors()[1].buff("talent:poca:studentSkills").is_some());
        }
        for _ in 0..9 {
            support::step(&mut b).unwrap();
        }
        let held = |i: usize| {
            let a = &b.actors()[i];
            a.buffs().iter().find(|f| f.key == "talent:poca:studentSkills").map(|f| f.mods()["atkPct"].as_f64().unwrap())
        };
        [0, 1, 2].map(held)
    };
    assert_eq!(drive(&[]), [None; 3]);
    assert_eq!(drive(&["char_197_poca"]), [None, Some(0.15), Some(0.15)]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bagpipe_with_her_module_gains_points_as_her_entrance_ends() {
    let mut b = scene(&["char_222_bpipe"], &[]);
    let mut gained = 0.;
    while b.actors()[0].is_entering() {
        let before = b.actors()[0].skill_points();
        support::step(&mut b).unwrap();
        gained = b.actors()[0].skill_points() - before;
        assert!(b.time() < 5.);
    }
    assert_eq!(gained, 4. + 1.);
}

/// Each player's deck counts its own cards, but on a shared field the talents of both serve either.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn players_on_one_field_share_their_deck_talents() {
    let battle = |ally: &str| {
        let mut left = medic_player(0, "band_equipment", MEDICAL, 0);
        let mut right = medic_player(1, "band_equipment", MEDICAL, 0);
        left["units"][0]["chessId"] = json!(GHOST);
        right["units"][0]["chessId"] = json!(ally);
        right["side"] = json!("R");
        let mut spec = field(vec![left, right]);
        spec["kind"] = json!("boss");
        spec["boss"] = json!({"poolHp":1000,"poolMax":1000});
        spec["rect"] = json!({"r0":0,"r1":5,"c0":0,"c1":20});
        spec["spawns"] = json!([]);
        spec["routes"] = json!([]);
        built(support::pack(), spec).unwrap()
    };
    assert!(predator(&battle(SKADI), 0));
    assert!(!predator(&battle(GHOST), 0));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn every_operator_with_a_deck_talent_is_listed() {
    use simcore_model::unit_content::{DECK_TALENTS, Talent};
    let season = support::season();
    let chess = season.raw()["chess"].as_object().unwrap();
    for (id, row) in chess {
        let Some(char_id) = row["charId"].as_str() else { continue };
        let mut spec = crate::base_spec();
        spec["players"][0]["units"] =
            json!([{"uid":1,"kind":"chess","chessId":id,"row":10,"col":5,"dir":"RIGHT","items":[]}]);
        let Ok(mut data) = support::pack().resolve(&spec) else { continue };
        data["effect"] = support::pack().effects().clone();
        let Ok(b) = support::build(&spec, &data) else { continue };
        let talents = &b.actors()[0].unit_content().unwrap().talents;
        let deck = talents.iter().any(|t| matches!(t, Talent::RosterPermanent { .. } | Talent::RosterValue { .. }));
        assert!(!deck || DECK_TALENTS.contains(&char_id), "{char_id}");
    }
}
