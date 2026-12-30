use crate::support;
use serde_json::{Value, json};
use simcore_engine::engine::{Battle, StatusEvent};
use simcore_model::combat::Status;

const GAS: &str = "chess_item_5_12_e_a";

const SLIME: &str = "enemy_1007_slime";

fn field(enemy: &str, kits: [&[&str]; 2]) -> (Battle, usize) {
    build_field(enemy, kits, "chess_char_1_10_a", 0)
}

fn build_field(enemy: &str, kits: [&[&str]; 2], partner: &str, skill: usize) -> (Battle, usize) {
    let mut spec =
        serde_json::from_str::<Value>(include_str!("../fixtures/crate.json")).unwrap()["spec"]
            .take();
    spec["players"][0]["units"]=json!(kits.iter().enumerate().map(|(i,items)|json!({
 "uid":i+1,"kind":"chess","chessId":if i==0 {"chess_char_1_10_a"}else{partner},"row":10,"col":1+i*2,"dir":if i==0 {"RIGHT"}else{"LEFT"},"items":items,"skillIndex":if i==0 {0}else{skill},"potential":6
 })).collect::<Vec<_>>());
    spec["players"][0]["bonds"] = json!({});
    spec["routes"][0]["start"] = json!([10, 7]);
    spec["spawns"] = json!([{"time":0.1,"enemyKey":enemy,"count":1,"routeIndex":0}]);
    spec["enemyOverrides"] = json!({"enemy_1007_slime":{"stats":{"atk":0,"maxHp":1000000.,"def":0,"res":0,"moveSpeed":0.01}}});
    let mut data = support::pack().resolve(&spec).unwrap();
    data["effect"] = support::pack().effects().clone();
    let mut b = support::build(&spec, &data).unwrap();
    step(&mut b, 6);
    let j = b
        .actors()
        .iter()
        .position(|a| a.is_enemy() && a.key() == enemy && a.alive)
        .unwrap();
    b.actor_mut(j).set_position((2., 10.));
    (b, j)
}

fn step(b: &mut Battle, n: usize) {
    for _ in 0..n {
        support::step(b).unwrap();
    }
}

fn remaining(b: &mut Battle, j: usize, s: Status, expected: usize) {
    let mut elapsed = 0;
    while b.actors()[j].has_catalogue_status(s.key()) && elapsed < 400 {
        step(b, 1);
        elapsed += 1usize;
    }
    assert!(
        elapsed.abs_diff(expected) <= 1,
        "{s:?}: got {elapsed}, expected {expected}"
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gas_only_doubles_stun_once() {
    for (kits, frames) in [
        ([&[][..], &[][..]], 75),
        ([&[GAS], &[]], 150),
        ([&[GAS], &[GAS]], 150),
        ([&[GAS, GAS], &[]], 150),
        ([&["chess_item_6_05_e_a"], &[GAS]], 150),
    ] {
        let (mut b, j) = field(SLIME, kits);
        assert!(b.body_in_current_range(0, j) && b.body_in_current_range(1, j));
        assert!(b.status(0, j, Status::Stun, 2.5));
        remaining(&mut b, j, Status::Stun, frames);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn melee_disarm_ignores_resistance() {
    for (s, frames) in [(Status::Stun, 75), (Status::Tremble, 150)] {
        let (mut b, j) = field(SLIME, [&[], &[]]);
        assert!(b.status(j, j, Status::Resist, 10.));
        assert!(b.status(0, j, s, 5.));
        remaining(&mut b, j, s, frames);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn groundbind_ignores_gas_and_resistance() {
    for (items, resist) in [(&[][..], false), (&[GAS], false), (&[], true)] {
        let (mut b, j) = field(SLIME, [items, &[]]);
        if resist {
            assert!(b.status(j, j, Status::Resist, 10.));
        }
        assert!(b.status(0, j, Status::Groundbind, 3.));
        remaining(&mut b, j, Status::Groundbind, 90);
    }

    // Siracusa and riot gear bind through the abnormal creator, whose groundbind the gas does lengthen.
    let (mut b, j) = field(SLIME, [&[GAS], &[]]);
    assert!(b.status(0, j, Status::Groundbind, 3.));
    let event = StatusEvent::abnormal_creator(Status::Groundbind, 2.);
    assert!(b.apply_status(Some(1), j, event));
    let binds = b.actors()[j]
        .buffs()
        .iter()
        .filter(|buff| buff.status_key() == "groundbind")
        .collect::<Vec<_>>();
    assert_eq!(binds.len(), 2);
    assert!(
        binds
            .iter()
            .all(|buff| Status::abnormal_buff_key(&buff.key))
    );
    remaining(&mut b, j, Status::Groundbind, 120);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn gas_tracks_entry_exit_and_last_carrier() {
    for mode in ["one_left", "death", "exit", "enter"] {
        let (mut b, j) = field(
            SLIME,
            [&[GAS], if mode == "one_left" { &[GAS] } else { &[] }],
        );
        if mode == "enter" {
            b.actor_mut(j).set_position((7., 10.));
            assert!(!b.body_in_current_range(0, j));
        }
        assert!(b.status(0, j, Status::Stun, 3.));
        step(&mut b, 30);
        let left = match mode {
            "enter" => {
                b.actor_mut(j).set_position((2., 10.));
                120
            }
            "exit" => {
                b.actor_mut(j).set_position((7., 10.));
                75
            }
            _ => {
                b.lose_hp(0, 100000., None, &[]);
                assert!(!b.actors()[0].alive);
                if mode == "death" { 75 } else { 150 }
            }
        };
        remaining(&mut b, j, Status::Stun, left);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn melee_disarm_is_not_fear() {
    for (key, can_fear, can_tremble) in [
        (SLIME, true, true),
        ("enemy_10196_ubba", false, true),
        ("enemy_1430_lrrook", true, false),
    ] {
        let (mut b, j) = field(key, [&[], &[]]);
        assert_eq!(b.status(0, j, Status::Fear, 1.), can_fear, "fear {key}");
        assert_eq!(
            b.status(0, j, Status::Tremble, 5.),
            can_tremble,
            "tremble {key}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn armor_rejects_groundbind() {
    for (key, lands) in [("enemy_1005_yokai", true), ("enemy_9027_acfnca", false)] {
        let (mut b, j) = field(key, [&[], &[]]);
        // Use a same-side source to isolate immunity from spawn protection.
        assert_eq!(b.status(j, j, Status::Groundbind, 20.), lands, "{key}");
        assert_eq!(b.actors()[j].has_catalogue_status("groundbind"), lands);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn vines_resist_each_eligible_control() {
    for (key, frames) in [(SLIME, 150), ("enemy_2052_smgia", 75)] {
        for s in [Status::Stun, Status::Cold, Status::Freeze] {
            let (mut b, j) = field(key, [&[], &[]]);
            assert!(b.status(0, j, s, 5.));
            remaining(&mut b, j, s, frames);
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn baton_checks_the_actual_resistible_effect() {
    use simcore_engine::engine::{SkillActivation, SpGainOptions, SpSource};
    use simcore_model::combat::DamageType;
    let hit =
        |b: &mut Battle, j| b.deal_damage(j, crate::support::ordinary_damage(Some(0), DamageType::Arts, 1000.));
    for item in ["chess_item_4_12_e_a", "chess_item_6_05_e_a"] {
        let (mut b, j) = build_field(SLIME, [&[item], &[]], "chess_char_5_21_a", 2);
        let base = hit(&mut b, j);
        assert!(base > 0.);
        b.gain_skill_points(1, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(1, SkillActivation::StoredCharge));
        let slowed = |b: &Battle| b.actors()[j].buffs().iter().any(|v| v.key == "slowdown");
        for _ in 0..90 {
            if slowed(&b) {
                break;
            }
            step(&mut b, 1);
        }
        assert!(slowed(&b));
        let damage = hit(&mut b, j);
        assert!(
            (damage - base * 1.3).abs() < 1e-5,
            "Closure S3: got {damage}, expected {}",
            base * 1.3
        );

        for (s, bonus) in [
            (Status::Stun, 1.3),
            (Status::Groundbind, 1.),
            (Status::Sluggish, 1.),
        ] {
            let (mut b, j) = field(SLIME, [&[item], &[]]);
            let base = hit(&mut b, j);
            assert!(b.status(0, j, s, 3.));
            let damage = hit(&mut b, j);
            assert!(
                (damage - base * bonus).abs() < 1e-5,
                "{s:?}: got {damage}, expected {}",
                base * bonus
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn tea_blast_respects_current_resistance() {
    for key in ["enemy_1203_sfhu", "enemy_1203_sfhu_2"] {
        let (mut b, j) = field(key, [&[], &[]]);
        assert!(b.status(0, 0, Status::Resist, 20.));
        b.lose_hp(j, 1000000., Some(0), &[]);
        let slowed = |b: &Battle, i: usize| {
            b.actors()[i]
                .buffs()
                .iter()
                .any(|v| v.key.starts_with("ab:teaBoom:"))
        };
        assert!(slowed(&b, 0) && slowed(&b, 1));
        step(&mut b, 220);
        assert!(slowed(&b, 0));
        step(&mut b, 10);
        assert!(slowed(&b, 1));
        assert!(!slowed(&b, 0), "{key} still slowed after 230 frames");
        step(&mut b, 215);
        assert!(slowed(&b, 1));
        step(&mut b, 10);
        assert!(!slowed(&b, 1));
    }
}

// Two applications of a status each keep their own clock, and 抵抗 shortens only some of them: 森蚺 S2's stun on the
// enemies she blocks and the stun of Quintus's tentacles ignore it. The stun holds until the last one ends.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn mixed_stuns_end_with_the_one_that_lasts_longest_under_resistance() {
    let unresisted = |span| {
        let mut event = StatusEvent::new(Status::Stun, span);
        event.resist_applied = true;
        event
    };
    let resisted = |span| StatusEvent::new(Status::Stun, span);
    for (first, second, frames) in [
        (resisted(0.5), unresisted(5.), 150),
        (unresisted(0.1), resisted(5.), 75),
        // 3 s resisted ends after 1.5 s, before the 2 s one.
        (resisted(3.), unresisted(2.), 60),
        (unresisted(2.), resisted(3.), 60),
    ] {
        let (mut b, j) = field(SLIME, [&[], &[]]);
        assert!(b.status(j, j, Status::Resist, 20.));
        assert!(b.apply_status(Some(0), j, first));
        assert!(b.apply_status(Some(1), j, second));
        remaining(&mut b, j, Status::Stun, frames);
    }
    // The gas lengthens the resistible one only.
    let (mut b, j) = field(SLIME, [&[GAS], &[]]);
    assert!(b.apply_status(Some(0), j, unresisted(0.1)));
    assert!(b.apply_status(Some(1), j, resisted(2.5)));
    remaining(&mut b, j, Status::Stun, 150);
}

// 抵抗 shortens 可露希尔's 迟钝: 0.5 halves its 3 s.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn closures_slow_down_follows_resistance() {
    use simcore_engine::engine::{SkillActivation, SpGainOptions, SpSource};
    for (resist, seconds) in [(false, 3.), (true, 1.5)] {
        let (mut b, j) = build_field(SLIME, [&[], &[]], "chess_char_5_21_a", 2);
        if resist {
            assert!(b.status(j, j, Status::Resist, 60.));
        }
        b.gain_skill_points(1, 100., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        assert!(b.activate_ready_skill(1, SkillActivation::StoredCharge));
        let left = (0..90)
            .find_map(|_| {
                step(&mut b, 1);
                let slow = b.actors()[j].buffs().iter().find(|v| v.key == "slowdown");
                slow.map(|v| v.left)
            })
            .expect("no 迟钝");
        assert!(
            (left - seconds).abs() < 0.04,
            "resist {resist}: {left} s left"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn riot_gear_passes_a_status_on_out_of_range_but_only_during_a_skill() {
    use crate::equipment_field::{setup, start};
    use simcore_engine::engine::SkillActivation;

    for (id, skill, spreads) in [("chess_char_1_07_b", 1, true), ("chess_char_4_08_a", 0, false)] {
        let mut spec = setup(id, &["chess_item_6_05_e_a"]);
        spec["players"][0]["units"][0]["skillIndex"] = json!(skill);
        spec["spawns"][0]["count"] = json!(2);
        spec["spawns"][0]["interval"] = json!(0.);
        spec["routes"][0]["start"] = json!([10, 0]);
        let mut b = start(&spec);
        if spreads {
            b.add_skill_charge(0);
            assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
        }
        for _ in 0..60 {
            if b.actors()[0].active {
                break;
            }
            step(&mut b, 1);
        }
        assert!(b.actors()[0].active, "{id}");
        let foes: Vec<_> = (0..b.actors().len()).filter(|&i| b.actors()[i].is_enemy()).collect();
        assert_eq!(foes.len(), 2);
        assert!(!b.body_in_current_range(0, foes[0]), "{id}");
        let mut passed = false;
        for _ in 0..40 {
            for &foe in &foes {
                b.actor_mut(foe).remove("stun");
            }
            assert!(b.status(0, foes[0], Status::Stun, 1.));
            passed |= b.actors()[foes[1]].has_catalogue_status(Status::Stun.key());
        }
        assert_eq!(passed, spreads, "{id}");
    }
}
