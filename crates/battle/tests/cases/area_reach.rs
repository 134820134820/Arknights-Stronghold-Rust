use crate::attack_field::{cast, defender, exit, field, op, step};
use crate::summon_field::{enemies, hits, watch};
use serde_json::json;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn greyy_ball_pulses_hit_only_ground_targets() {
    let mut b = field(vec![op("chess_char_2_14_b", 1, 6)], 8, 2);
    let ids = enemies(&b);
    b.actor_mut(ids[1]).set_enemy_flight(true);
    cast(&mut b);
    step(&mut b, 50);
    exit(&mut b, 0, false);
    step(&mut b, 15);
    let hp = ids.iter().map(|&i| b.actors()[i].hp()).collect::<Vec<_>>();
    step(&mut b, 55);
    assert!(b.actors()[ids[0]].hp() < hp[0]);
    assert_eq!(b.actors()[ids[1]].hp(), hp[1]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn meteorite_burst_reaches_115_but_not_135() {
    // Outside both the 1.2 circle and a slime's additional 0.1 trigger radius.
    for (gap, expected) in [(1.05, 2), (1.15, 2), (1.25, 2), (1.35, 1)] {
        let mut b = field(vec![op("chess_char_1_17_b", 1, 6)], 8, 2);
        let ids = enemies(&b);
        let (x, y) = b.actors()[ids[0]].position();
        b.actor_mut(ids[1]).set_position((x, y + gap));
        cast(&mut b);
        step(&mut b, 40);
        let debuffed = ids
            .iter()
            .filter(|&&j| b.actors()[j].buffs().iter().any(|v| v.key.starts_with("meteo:def")))
            .count();
        assert_eq!(debuffed, expected, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn brigid_bounce_reaches_16_but_not_19() {
    // Leave the touching case (1.7 + 0.1) to the physics overlap tests.
    for (gap, expected) in [(1.4, 2), (1.6, 2), (1.75, 2), (1.9, 1)] {
        let mut b = field(vec![op("chess_char_3_15_b", 0, 6)], 8, 2);
        let ids = enemies(&b);
        let (x, y) = b.actors()[ids[0]].position();
        b.actor_mut(ids[1]).set_position((x, y + gap));
        cast(&mut b);
        step(&mut b, 60);
        let hit = ids
            .iter()
            .filter(|&&j| b.actors()[j].hp_ratio() < 1.)
            .count();
        assert_eq!(hit, expected, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn reed_fireballs_require_contact_at_carrier() {
    for (col, air) in [(6, false), (9, false), (6, true)] {
        let mut units = vec![op("char_1020_reed2", 1, 6)];
        for row in [8, 10] {
            let mut u = defender(6);
            u["row"] = json!(row);
            units.push(u);
        }
        let mut b = field(units, col, 1);
        let j = enemies(&b)[0];
        b.actor_mut(j).set_enemy_flight(air);
        cast(&mut b);
        watch(&mut b);
        step(&mut b, 110);
        assert_eq!(
            hits(&b).fire > 0,
            col == 6 && !air,
            "{col} {air} {:?}",
            hits(&b)
        );
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn six_motes_do_not_bind_a_cluster_at_the_center() {
    for col in [8, 6] {
        let mut b = field(vec![op("chess_char_6_12_b", 1, 6)], col, 6);
        watch(&mut b);
        cast(&mut b);
        let mut peak = 0;
        for _ in 0..145 {
            let before = hits(&b).mote;
            step(&mut b, 1);
            peak = peak.max(hits(&b).mote - before);
        }
        assert_eq!(hits(&b).mote > 0, col == 8, "{col} {:?}", hits(&b));
        assert!(peak <= 1, "{peak} simultaneous hits at column {col}");
    }
}

// Ulpian's net takes enemies within a 0.8 circle on its target; a slime's trigger adds 0.1.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpia_net_reaches_08_around_its_target() {
    for (gap, expected) in [(0.85, 2), (0.95, 1), (1.4, 1)] {
        let mut b = field(vec![op("chess_char_5_10_a", 0, 3)], 6, 2);
        let ids = enemies(&b);
        let (x, y) = b.actors()[ids[0]].position();
        b.actor_mut(ids[1]).set_position((x, y + gap));
        cast(&mut b);
        step(&mut b, 60);
        let hit = ids
            .iter()
            .filter(|&&j| b.actors()[j].hp_ratio() < 1.)
            .count();
        assert_eq!(hit, expected, "{gap}");
    }
}
