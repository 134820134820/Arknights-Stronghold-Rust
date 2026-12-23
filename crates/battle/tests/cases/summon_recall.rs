use crate::attack_field::{board_spec, defender, exit, field, op, step};
use crate::summon_field::token;
use crate::support;
use serde_json::json;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn typewriter_leaves_only_with_its_owner() {
    for kill in [false, true] {
        let mut b = field(
            vec![
                op("chess_char_5_23_b", 1, 6),
                token("token_10026_bgsnow_subbow", 7),
                defender(8),
            ],
            10,
            1,
        );
        step(&mut b, 50);
        assert!(b.actors()[1].alive);
        exit(&mut b, 2, kill);
        assert!(b.actors()[1].alive);
        exit(&mut b, 0, kill);
        assert!(!b.actors()[1].alive);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn crawler_leaves_only_with_its_owner() {
    for kill in [false, true] {
        let mut b = field(
            vec![
                op("chess_char_3_21_b", 1, 6),
                token("token_10041_cathy_catsld", 7),
                defender(8),
            ],
            10,
            1,
        );
        step(&mut b, 50);
        assert!(b.actors()[1].alive);
        exit(&mut b, 2, kill);
        assert!(b.actors()[1].alive);
        exit(&mut b, 0, kill);
        assert!(!b.actors()[1].alive);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn seaborn_leaves_only_with_its_owner() {
    for kill in [false, true] {
        let mut b = field(
            vec![
                op("chess_char_6_03_b", 1, 6),
                token("token_10017_skadi2_dedant", 7),
                defender(8),
            ],
            10,
            1,
        );
        step(&mut b, 50);
        assert!(b.actors()[1].alive);
        exit(&mut b, 2, kill);
        assert!(b.actors()[1].alive);
        exit(&mut b, 0, kill);
        assert!(!b.actors()[1].alive);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn returning_seaborn_is_also_recalled() {
    let id = "token_10017_skadi2_dedant";
    let mut b = field(vec![op("chess_char_6_03_b", 1, 6), token(id, 7)], 12, 1);
    assert!(b.actors()[1].alive);
    for _ in 0..2050 {
        step(&mut b, 1);
        if b.actors()
            .iter()
            .skip(b.operator_count())
            .any(|a| a.alive && a.key() == id)
        {
            break;
        }
    }
    let t = b
        .actors()
        .iter()
        .enumerate()
        .skip(b.operator_count())
        .find(|(_, a)| a.alive && a.key() == id)
        .map(|(i, _)| i)
        .unwrap();
    assert_eq!(b.actors()[t].summon_owner(), Some(0));
    exit(&mut b, 0, true);
    assert!(!b.actors()[t].alive);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn late_devices_leave_only_with_their_owner() {
    let mut leaked = Vec::new();
    for (id, skill, device) in [
        ("chess_char_3_19_b", 0, "token_10018_robrta_mach"),
        ("chess_char_5_20_b", 0, "token_10050_monstr_prosts"),
        ("char_4117_ray", 0, "token_10034_ray_sndbst"),
        ("chess_char_4_20_b", 1, "token_10029_slent2_protrb"),
        ("char_2027_wang", 0, "token_10064_wang_stone1"),
    ] {
        let mut b = field(vec![op(id, skill, 5), op(id, skill, 7)], 12, 1);
        let a = b.spawn_kit_token(0, device, (9, 6), |_, _| {}).unwrap();
        let other = b.spawn_kit_token(1, device, (9, 8), |_, _| {}).unwrap();
        assert!(b.actors()[a].alive && b.actors()[other].alive);
        exit(&mut b, 0, false);
        assert!(b.actors()[other].alive, "{id}");
        if b.actors()[a].alive {
            leaked.push(id);
        }
    }
    assert!(leaked.is_empty(), "{leaked:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn owner_exit_recalls_only_its_own_cannon_or_manifold() {
    let mut survivors = Vec::new();
    for owner in [0, 2] {
        for killed in [false, true] {
            let mut manifold = token("token_10030_mlyss_wtrman", 6);
            manifold["ownerUid"] = json!(3);
            let mut b = field(
                vec![
                    op("chess_char_4_05_b", 0, 3),
                    token("token_10009_weedy_cannon", 4),
                    op("chess_char_6_19_b", 0, 5),
                    manifold,
                ],
                11,
                1,
            );
            for i in [1, 3] {
                assert!(b.actors()[i].is_alive());
                assert_eq!(b.actors()[i].summon_owner(), Some(i - 1));
            }
            exit(&mut b, owner, killed);
            assert!(b.actors()[3 - owner].is_alive());
            if b.actors()[owner + 1].is_alive() {
                survivors.push((owner, killed));
            }
        }
    }
    assert!(survivors.is_empty(), "{survivors:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn recalled_cannon_and_manifold_stay_off_field_while_their_owners_are_absent() {
    for killed in [false, true] {
        let mut manifold = token("token_10030_mlyss_wtrman", 6);
        manifold["ownerUid"] = json!(3);
        let mut spec = board_spec(
            vec![
                op("chess_char_4_05_b", 0, 3),
                token("token_10009_weedy_cannon", 4),
                op("chess_char_6_19_b", 0, 5),
                manifold,
                defender(7),
            ],
            "enemy_1007_slime",
            11,
            1,
        );
        spec["spawns"][0]["time"] = json!(60);
        let pack = support::pack();
        let mut data = pack.resolve(&spec).unwrap();
        data["effect"] = pack.effects().clone();
        // Keep the owners out past both token cooldowns without altering the tokens.
        for owner in [0, 2] {
            data["unit"]["units"][0][owner]["definition"]["stats"]["respawnTime"] = json!(90);
        }
        let mut b = support::build(&spec, &data).unwrap();
        step(&mut b, 16);
        for owner in [0, 2] {
            assert!(b.actors()[owner + 1].is_alive());
            assert_eq!(b.actors()[owner + 1].summon_owner(), Some(owner));
            exit(&mut b, owner, killed);
        }
        for frame in 1..=30 * 40 {
            step(&mut b, 1);
            assert!(!b.actors()[0].is_alive() && !b.actors()[2].is_alive());
            assert!(
                !b.actors()
                    .iter()
                    .any(|a| { a.is_alive() && matches!(a.summon_owner(), Some(0 | 2)) }),
                "owned token returned on frame {frame}, killed={killed}"
            );
        }
    }
}
