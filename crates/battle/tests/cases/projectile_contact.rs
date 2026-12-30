use crate::attack_field::{
    board_spec, build_board, cast, defender, exit, field, op, scenario, step,
};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::unit_content::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn physics_edge_wolf_aura_during_rebirth() {
    for (gap, hit) in [(1.4, true), (1.8, false), (1.7, true)] {
        let mut b = scenario(vec![defender(6)], "enemy_1535_wlfmster", 10, 1);
        let j = enemies(&b)[0];
        let (x, y) = b.actors()[0].position();
        b.actor_mut(j).set_position((x, y + gap));
        b.lose_hp(j, 1e7, None, &[]);
        step(&mut b, 4);
        assert_eq!(
            b.actors()[0]
                .buffs()
                .iter()
                .any(|v| v.key == "ab:ancientAwe"),
            hit,
            "{gap}"
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn physics_edge_archet_pursuit() {
    for (gap, hit) in [(1.4, true), (1.65, false), (1.55, true)] {
        let mut b = field(vec![op("chess_char_3_16_b", 1, 6)], 8, 2);
        let ids = enemies(&b);
        let (x, y) = b.actors()[ids[0]].position();
        b.actor_mut(ids[1]).set_position((x + 0.01, y + gap));
        let hp = b.actors()[ids[1]].hp();
        cast(&mut b);
        step(&mut b, 40);
        assert_eq!(b.actors()[ids[1]].hp() < hp, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn physics_edge_moving_bolt() {
    for (gap, hit) in [(0.2, true), (0.6, false), (0.5, true)] {
        let mut b = field(vec![defender(6)], 10, 1);
        let j = enemies(&b)[0];
        let (x, y) = b.actors()[0].position();
        b.actor_mut(j).set_position((x + 2., y + gap));
        let hp = b.actors()[0].hp();
        b.enemy_line_projectile(j, (-1., 0.), 5., 1., 0.3, |b, k, _, _| {
            b.lose_hp(k, 50., None, &[]);
            true
        });
        step(&mut b, 20);
        assert_eq!(b.actors()[0].hp() < hp, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn acrbot_death_blast_overlaps_trigger() {
    for (gap, hit) in [(1.6, true), (1.85, false), (1.75, true)] {
        let mut b = field(vec![op("chess_char_5_22_b", 0, 6)], 10, 1);
        let j = enemies(&b)[0];
        let (x, y) = b.actors()[0].position();
        b.actor_mut(j).set_position((x, y + 1.));
        let hp = b.actors()[j].hp();
        exit(&mut b, 0, true);
        step(&mut b, 21);
        assert_eq!(b.actors()[j].hp(), hp);
        b.actor_mut(j).set_position((x, y + gap));
        step(&mut b, 1);
        assert_eq!(b.actors()[j].hp() < hp, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn contact_capture_soul_uses_both_triggers() {
    for wizard in ["enemy_1429_lrwzrd", "enemy_1431_lrmzrd"] {
        for (gap, hit) in [(0.2, true), (0.55, false), (0.45, true)] {
            let mut spec = board_spec(vec![defender(5)], wizard, 10, 1);
            let route = spec["routes"][0].clone();
            spec["routes"].as_array_mut().unwrap().push(route);
            spec["routes"][1]["start"] = json!([9, 7]);
            spec["spawns"].as_array_mut().unwrap().push(json!({"time":0.2,"enemyKey":"enemy_1428_lrsoul","count":1,"interval":0.1,"routeIndex":1}));
            let mut b = build_board(spec);
            step(&mut b, 16);
            let [a, s]: [usize; 2] = enemies(&b).try_into().unwrap();
            assert_eq!(b.actors()[s].key(), "enemy_1428_lrsoul");
            assert!(b.actors()[s].alive);
            let (x, y) = b.actors()[a].position();
            b.actor_mut(s).set_position((x, y + gap));
            step(&mut b, 1);
            assert_eq!(!b.actors()[s].alive, hit, "{wizard} {gap}");
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn contact_healing_blast_catches_injured_enemy() {
    for (gap, hit) in [(1.1, true), (1.35, false), (1.25, true)] {
        let mut spec = board_spec(vec![defender(5)], "enemy_10156_mncrer", 10, 2);
        spec["enemyOverrides"]["enemy_10156_mncrer"]["stats"]["atk"] = json!(100);
        let mut b = build_board(spec);
        step(&mut b, 16);
        let ids = enemies(&b);
        let (x, y) = b.actors()[ids[0]].position();
        let j = ids[1];
        b.actor_mut(j).set_position((x, y + gap));
        b.lose_hp(j, 5000., None, &[]);
        let hp = b.actors()[j].hp();
        exit(&mut b, ids[0], true);
        step(&mut b, 23);
        assert_eq!(b.actors()[j].hp() > hp, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_priests_last_blessing_heals_who_is_there_as_it_ends() {
    for leaves in [true, false] {
        let mut spec = board_spec(vec![defender(5)], "enemy_10156_mncrer", 10, 2);
        spec["enemyOverrides"]["enemy_10156_mncrer"]["stats"]["atk"] = json!(100);
        let mut b = build_board(spec);
        step(&mut b, 16);
        let ids = enemies(&b);
        let (x, y) = b.actors()[ids[0]].position();
        let j = ids[1];
        let (near, far) = ((x, y + 0.5), (x, y + 3.));
        b.actor_mut(j).set_position(if leaves { near } else { far });
        b.lose_hp(j, 5000., None, &[]);
        let hp = b.actors()[j].hp();
        exit(&mut b, ids[0], true);
        step(&mut b, 18);
        assert_eq!(b.actors()[j].hp(), hp);
        b.actor_mut(j).set_position(if leaves { far } else { near });
        step(&mut b, 5);
        assert_eq!(b.actors()[j].hp() > hp, !leaves, "{leaves}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn contact_pompeii_blast_reaches_second_ally() {
    for (gap, hit) in [(1.3, true), (1.7, false), (1.55, true)] {
        let mut b = scenario(vec![defender(6), defender(8)], "enemy_1050_lslime", 10, 1);
        let j = enemies(&b)[0];
        let (x, y) = b.actors()[0].position();
        b.actor_mut(j).set_position((x, y));
        step(&mut b, 4);
        assert!(b.actors()[0].is_blocking());
        let (x, y) = b.actors()[j].position();
        b.actor_mut(1).set_position((x, y + gap));
        let hp = b.actors()[1].hp();
        step(&mut b, 304);
        assert_eq!(b.actors()[1].hp() < hp, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn wisdel_mark_checks_centres_but_shock_checks_triggers() {
    #[derive(Debug, Default)]
    struct Hits {
        bomb: Vec<usize>,
        shock: Vec<usize>,
    }
    let mut b = field(vec![op("char_1035_wisdel", 2, 6)], 8, 4);
    let ids = enemies(&b);
    let (x, y) = b.actors()[ids[0]].position();
    b.hooks_mut().on_damage_hit.on(0, false, |b, j, d| {
        let hits = b.content_mut().get_or_default::<Hits>();
        if d.tags.contains(&"wisdel:bomb") {
            hits.bomb.push(j);
        }
        if d.tags.contains(&"wisdel:shock") {
            hits.shock.push(j);
        }
    });
    cast(&mut b);
    for _ in 0..210 {
        // Keep the trial distances fixed through the projectile and its first shock.
        b.actor_mut(ids[0]).set_position((x, y));
        for (&j, gap) in ids[1..].iter().zip([1.05, 1.15, 2.55]) {
            b.actor_mut(j).set_position((x + 0.02, y + gap));
        }
        step(&mut b, 1);
        if b.content()
            .get::<Hits>()
            .is_some_and(|h| !h.bomb.is_empty())
        {
            break;
        }
    }
    let hits = b.content().get::<Hits>().unwrap();
    assert!(hits.shock.contains(&ids[3]), "{hits:?}");
    assert!(hits.bomb.contains(&ids[1]), "{hits:?}");
    assert!(!hits.bomb.contains(&ids[2]), "{hits:?}");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn pipe_echo_projectile_overlaps_but_element_spread_checks_centres() {
    let mut spec = board_spec(
        vec![defender(3), defender(4), defender(5)],
        "enemy_9021_acduml",
        10,
        1,
    );
    spec["enemyOverrides"]["enemy_9021_acduml"]["stats"]["atk"] = json!(100);
    // Keep the echo alive through ten hits to switch to the pipe's dark form.
    spec["enemyOverrides"]["enemy_9023_acdums"] =
        json!({"stats":{"atk":0,"maxHp":10000,"moveSpeed":0.001}});
    spec["spawns"].as_array_mut().unwrap().push(
        json!({"time":0.2,"enemyKey":"enemy_9023_acdums","count":1,"interval":0.1,"routeIndex":0}),
    );
    let mut b = build_board(spec);
    step(&mut b, 16);
    let ids = enemies(&b);
    let echo = ids[1];
    assert_eq!(b.actors()[echo].key(), "enemy_9023_acdums");
    for i in 0..3 {
        b.actor_mut(i).set_no_attack(true);
    }
    for _ in 0..10 {
        b.deal_damage(echo, crate::support::ordinary_damage(Some(0), DamageType::Arts, 1.));
    }
    for _ in 0..2000 {
        b.actor_mut(echo).set_position((9., 9.));
        for (i, x) in [7.05, 6.35, 6.15].into_iter().enumerate() {
            b.actor_mut(i).set_position((x, 9.));
        }
        step(&mut b, 1);
        if b.actors()[1].element_total() > 0. {
            break;
        }
    }
    let gauges = [0, 1, 2].map(|i| b.actors()[i].element_total());
    // The primary is 1.95 from the 1.8 projectile. Spread is 0.8 in this season.
    assert_eq!(gauges, [50., 25., 0.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lite_edges_drummer_strike_uses_centres() {
    let mut spec = board_spec(
        vec![defender(4), defender(5), defender(6)],
        "enemy_1376_ltndru",
        10,
        1,
    );
    spec["enemyOverrides"]["enemy_1376_ltndru"]["stats"]["atk"] = json!(150);
    let mut b = build_board(spec);
    step(&mut b, 16);
    let j = enemies(&b)[0];
    for (i, x) in [7., 6.1, 5.85].into_iter().enumerate() {
        b.actor_mut(i).set_position((x, 9.));
        b.actor_mut(i).set_no_attack(true);
    }
    let before = [1, 2].map(|i| b.actors()[i].hp());
    for _ in 0..650 {
        b.actor_mut(j).set_position((8., 9.));
        step(&mut b, 1);
    }
    assert!(b.actors()[1].hp() < before[0]);
    assert_eq!(b.actors()[2].hp(), before[1]);
}

// The drummer attacks within a radius of 1.5.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn the_drummer_attacks_within_its_selector_radius() {
    for (x, reached) in [(6.6, true), (6.2, false)] {
        let mut spec = board_spec(vec![defender(4)], "enemy_1376_ltndru", 10, 1);
        spec["enemyOverrides"]["enemy_1376_ltndru"]["stats"]["atk"] = json!(150);
        let mut b = build_board(spec);
        step(&mut b, 16);
        let j = enemies(&b)[0];
        b.actor_mut(0).set_position((x, 9.));
        b.actor_mut(0).set_no_attack(true);
        let before = b.actors()[0].hp();
        for _ in 0..90 {
            b.actor_mut(j).set_position((8., 9.));
            step(&mut b, 1);
        }
        assert_eq!(b.actors()[0].hp() < before, reached, "{x}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn lite_edges_beast_trample_uses_centres() {
    let mut spec = board_spec(vec![defender(4), defender(5)], "enemy_2124_dyjsfg", 10, 1);
    spec["enemyOverrides"]["enemy_2124_dyjsfg"]["stats"]["atk"] = json!(150);
    let mut b = build_board(spec);
    step(&mut b, 16);
    let j = enemies(&b)[0];
    for (i, x) in [6.5, 6.25].into_iter().enumerate() {
        b.actor_mut(i).set_position((x, 9.));
        b.actor_mut(i).set_no_attack(true);
    }
    let before = [0, 1].map(|i| b.actors()[i].hp());
    for _ in 0..80 {
        b.actor_mut(j).set_position((8., 9.));
        step(&mut b, 1);
    }
    assert!(b.actors()[0].hp() < before[0]);
    assert_eq!(b.actors()[1].hp(), before[1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dkmage_bounces_within_its_projectile_circle() {
    let key = "enemy_1225_dkmage";
    for (gap, expected) in [(1.5, true), (1.90, true), (1.98, false)] {
        let mut spec = board_spec(vec![defender(6), defender(8)], key, 10, 1);
        spec["enemyOverrides"][key]["stats"]["atk"] = json!(500);
        let mut b = build_board(spec);
        step(&mut b, 16);
        let mage = enemies(&b)[0];
        let (x, y) = b.actors()[0].position();
        b.actor_mut(1).set_position((x + gap, y));
        let before = b.actors()[1].hp();
        assert!(b.actors()[1].alive);
        let mut event = crate::support::ordinary_damage(Some(mage), DamageType::Arts, 500.);
        event = b.begin_enemy_attack(mage, event.kind).bind(event);
        event.path = simcore_engine::engine::DamagePath::Ranged;
        assert!(b.deal_damage(0, event) > 0.);
        assert_eq!(b.actors()[1].hp() < before, expected, "gap {gap}");
    }
}
