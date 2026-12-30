use crate::attack_field::{
    board_spec, build_board, cast, defender, exit, field, op, scenario, step,
};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::unit_content::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn collider_query_uses_the_enemy_box() {
    for (enemy, large) in [("enemy_1007_slime", false), ("enemy_1428_lrsoul", true)] {
        let b = scenario(vec![defender(5)], enemy, 9, 1);
        let i = enemies(&b)[0];
        let (x, y) = b.actors()[i].position();
        for (gap, hit) in [(1.05, true), (1.2, large), (1.3, false)] {
            assert_eq!(
                b.foes_in_collider_radius((x + gap, y), 1.).contains(&i),
                hit,
                "{enemy} gap={gap}"
            );
        }
    }
}

// Count only the second target's hits. The first target is closer to the exit.
fn secondary_hits(id: &str, gap: f64) -> (usize, usize, usize) {
    #[derive(Debug, Default)]
    struct Secondary(usize, usize, usize, usize);
    let mut b = field(vec![op(id, 0, 6)], 8, 2);
    let ids = enemies(&b);
    let (x, y) = b.actors()[ids[0]].position();
    let second = ids[1];
    b.actor_mut(second).set_position((x + 0.01, y + gap));
    b.actor_mut(0)
        .content_mut()
        .insert(Secondary(0, 0, 0, second));
    b.hooks_mut().on_damage_hit.on(0, false, |b, j, d| {
        if d.source != Some(0) || j != b.actors()[0].content().get::<Secondary>().unwrap().3 {
            return;
        }
        let h = b.actor_mut(0).content_mut().get_or_default::<Secondary>();
        if d.tags.contains(&"splash") {
            h.0 += 1;
        }
        if d.tags.contains(&"aftershock") {
            h.1 += 1;
        }
        h.2 += 1;
    });

    step(&mut b, 75);
    let h = b.actors()[0].content().get::<Secondary>().unwrap();
    (h.0, h.1, h.2)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn splash_checks_trigger_overlap() {
    for (gap, hit) in [(0.8, true), (1.06, false), (0.95, true)] {
        assert_eq!(secondary_hits("chess_char_2_14_b", gap).0 > 0, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn aftershock_checks_trigger_overlap() {
    for (gap, hit) in [(0.8, true), (1.06, false), (0.95, true)] {
        assert_eq!(secondary_hits("chess_char_2_14_b", gap).1 > 0, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chain_checks_trigger_overlap() {
    for (gap, hit) in [(1.6, true), (1.85, false), (1.75, true)] {
        assert_eq!(secondary_hits("chess_char_2_22_b", gap).2 > 0, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn shade_checks_trigger_overlap() {
    for (gap, hit) in [(1.7, true), (2.1, false), (2., true)] {
        let mut b = scenario(vec![defender(6)], "enemy_9034_acblk", 10, 1);
        let j = enemies(&b)[0];
        let (x, y) = b.actors()[0].position();
        let base = b.actors()[0].block_capacity();
        b.actor_mut(j).set_position((x, y + gap));
        step(&mut b, 3);
        assert_eq!(b.actors()[0].block_capacity() < base, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_skill_selector_checks_ally_trigger() {
    for (gap, hit) in [(0.9, true), (1.3, false), (1.2, true)] {
        let mut b = scenario(vec![defender(6)], "enemy_9008_acbunn", 10, 1);
        let j = enemies(&b)[0];
        let (x, y) = b.actors()[0].position();
        b.actor_mut(j).set_position((x, y + gap));
        assert_eq!(b.enemy_skill_targets(j, 1.).contains(&0), hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn winbom_death_circle_hits_allied_trigger() {
    for (key, gap, hit) in [
        ("enemy_1385_winbom", 1.4, true),
        ("enemy_1385_winbom", 1.85, false),
        ("enemy_1385_winbom_2", 1.7, true),
    ] {
        let mut spec = board_spec(vec![defender(6)], key, 10, 2);
        spec["enemyOverrides"][key]["stats"]["atk"] = json!(500);
        let mut b = build_board(spec);
        step(&mut b, 16);
        let j = enemies(&b)[0];
        let (x, y) = b.actors()[0].position();
        let initial = if hit { 2. } else { 1.4 };
        b.actor_mut(j).set_position((x, y + initial));
        let hp = b.actors()[0].hp();
        exit(&mut b, j, true);
        let frames = (1. / b.dt()).round() as usize;
        // advance_tick runs timers at the start of a frame, before advancing the clock.
        step(&mut b, frames);
        assert_eq!(b.actors()[0].hp(), hp, "the blast must wait one second");
        // The death position is fixed, the targets are picked when the projectile expires.
        b.actor_mut(0).set_position((x, y + initial - gap));
        step(&mut b, 1);
        assert_eq!(b.actors()[0].hp() < hp, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn greyy_ball_circle_touches_secondary_trigger() {
    for (gap, hit) in [(0.9, true), (1.15, false), (1.05, true)] {
        let mut b = field(vec![op("chess_char_2_14_b", 1, 6)], 8, 2);
        let ids = enemies(&b);
        let (x, y) = b.actors()[ids[0]].position();
        b.actor_mut(ids[1]).set_position((x + 0.01, y + gap));
        cast(&mut b);
        step(&mut b, 50);
        exit(&mut b, 0, false);
        step(&mut b, 15);
        let hp = b.actors()[ids[1]].hp();
        step(&mut b, 55);
        assert_eq!(b.actors()[ids[1]].hp() < hp, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn friendly_zone_uses_ally_triggers_and_keeps_occupancy_distinct() {
    use simcore_engine::engine::TileCoverage;
    for (enemy, touches) in [("enemy_1007_slime", false), ("enemy_1428_lrsoul", true)] {
        let mut b = scenario(vec![defender(6)], enemy, 10, 1);
        let j = enemies(&b)[0];
        b.actor_mut(j).set_position((8.7, 9.));
        let a = &b.actors()[j];
        assert_eq!(a.overlaps_tiles(&[(9, 8)], TileCoverage::Collider), touches);
        assert!(!a.overlaps_tiles(&[(9, 8)], TileCoverage::Occupied));
        let (x, y) = b.actors()[0].position();
        for (gap, hit) in [(0.9, true), (1.3, false), (1.2, true)] {
            assert_eq!(
                b.allies_in_radius(0, (x + gap, y), 1.).contains(&0),
                hit,
                "{gap}"
            );
        }
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trigger_overlap_heyak_outer_lane() {
    for (gap, hit) in [(0.45, true), (0.65, false), (0.55, true)] {
        let mut b = field(vec![op("chess_char_4_18_b", 2, 6)], 8, 2);
        let ids = enemies(&b);
        let j = ids[1];
        b.actor_mut(j).set_position((8., 10. + gap));
        let hp = b.actors()[j].hp();
        cast(&mut b);
        step(&mut b, 120);
        assert_eq!(b.actors()[j].hp() < hp, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trigger_overlap_pollution_targets() {
    for (gap, hit) in [(1.9, true), (2.3, false), (2.2, true)] {
        let mut b = scenario(vec![defender(6)], "enemy_1267_nhpbr", 10, 2);
        let j = enemies(&b)[0];
        let (x, y) = b.actors()[0].position();
        b.actor_mut(j).set_position((x, y + gap));
        let hp = b.actors()[0].hp();
        exit(&mut b, j, true);
        step(&mut b, 70);
        assert_eq!(b.actors()[0].hp() < hp, hit, "{gap}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn trigger_overlap_hbound_miss_uses_same_zone_as_damage() {
    for (gap, hit) in [(1.4, true), (1.65, false), (1.55, true)] {
        let mut b = field(vec![op("chess_char_3_05_b", 0, 6)], 8, 2);
        let ids = enemies(&b);
        let (x, y) = b.actors()[ids[0]].position();
        let j = ids[1];
        b.actor_mut(j).set_position((x + 0.01, y + gap));
        cast(&mut b);
        step(&mut b, 65);
        let mut missed = false;
        for _ in 1..=100 {
            let mut d = crate::support::ordinary_damage(Some(j), DamageType::Arts, 2.);
            d = b.begin_enemy_attack(j, d.kind).bind(d);
            let hp = b.actors()[0].hp();
            b.deal_damage(0, d);
            missed |= b.actors()[0].hp() == hp;
        }
        assert_eq!(missed, hit, "{gap}");
    }
}
