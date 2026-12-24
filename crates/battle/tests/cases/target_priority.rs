use crate::attack_field::{cast, defender, field, op, step};
use crate::summon_field::{enemies, hits, watch};
use serde_json::json;
use simcore_engine::engine::{Battle, DamageEvent, StatusEvent};
use simcore_engine::unit_content::DamageType;
use simcore_model::combat::{Status, TargetPriority};

#[derive(Debug, Default)]
struct Countered(Vec<usize>);

/// The enemies Jackie's counter hits after she dodges a blow of `attacker`: it lands on her clip's event.
fn countered(b: &mut Battle, attacker: usize) -> Vec<usize> {
    b.hooks_mut().on_damage_landing.on(0, false, |b, j, d, _| {
        if d.tags.contains(&"jaksel:counter") {
            b.content_mut().get_or_default::<Countered>().0.push(j);
        }
    });
    b.deal_damage(0, DamageEvent::new(Some(attacker), DamageType::Phys, 500.));
    step(b, 30);
    std::mem::take(&mut b.content_mut().get_or_default::<Countered>().0)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jack_counters_the_blocked_enemy_before_an_in_range_attacker() {
    for blocked in [false, true] {
        let mut b = field(vec![op("chess_char_1_12_b", 1, 6)], 7, 2);
        cast(&mut b);
        step(&mut b, 12);
        let ids = enemies(&b);
        let (attacker, other) = (ids[0], ids[1]);
        let pos = if blocked {
            b.actors()[0].position()
        } else {
            (10., 9.)
        };
        b.actor_mut(other).set_position(pos);
        b.search_blockees(0);
        assert_eq!(b.actors()[other].blocker() == Some(0), blocked);
        assert!(b.unsorted_range_targets(0).contains(&attacker));
        b.actor_mut(0).put(simcore_engine::engine::Buff::new(
            "test:dodge",
            json!({"dodgePhys":1.}),
        ));
        let target = if blocked { other } else { attacker };
        assert_eq!(countered(&mut b, attacker), [target]);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn jack_evades_but_cannot_counter_beyond_ground_reach() {
    for (col, air) in [(7, false), (10, false), (7, true)] {
        let mut b = field(vec![op("chess_char_1_12_b", 1, 6)], col, 1);
        cast(&mut b);
        step(&mut b, 12);
        let j = enemies(&b)[0];
        b.actor_mut(j).set_enemy_flight(air);
        b.actor_mut(0).put(simcore_engine::engine::Buff::new(
            "test:dodge",
            json!({"dodgePhys":1.}),
        ));
        let before = b.actors()[0].hp();
        let hits = countered(&mut b, j).len();
        assert_eq!(b.actors()[0].hp(), before);
        assert_eq!(hits, usize::from(col == 7 && !air));
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn swire_chooses_healing_instead_of_cutting() {
    for wounded in [false, true] {
        let mut b = field(vec![op("char_1033_swire2", 0, 6), defender(5)], 7, 1);
        step(&mut b, 90);
        if wounded {
            b.lose_hp(1, 0.8 * b.actors()[1].max_hp(), None, &[]);
        }
        let hp = b.actors()[1].hp();
        watch(&mut b);
        step(&mut b, 30);
        assert_eq!(b.actors()[1].hp() > hp, wounded);
        assert_eq!(hits(&b).body == 0, wounded);
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn overlapping_blocked_enemies_use_hatred_buckets_then_creation_order() {
    let mut leto = op("chess_char_1_16_b", 1, 6);
    leto["row"] = json!(11);
    let mut spec = crate::attack_field::board_spec(vec![leto], "enemy_1007_slime", 10, 2);
    spec["stageId"] = json!("act3autochess_m02");
    let mut b = crate::attack_field::build_board(spec);
    step(&mut b, 30);
    let ids = enemies(&b);
    let (first, second) = (ids[0], ids[1]);
    b.reposition_enemy(first, (6.695, 10.913));
    b.reposition_enemy(second, (6.689, 10.920));
    b.search_blockees(0);
    step(&mut b, 1);
    for i in [first, second] {
        assert_eq!(b.actors()[i].blocker(), Some(0));
    }
    // Held, they glide apart; put them back to compare the first positions.
    b.reposition_enemy(first, (6.695, 10.913));
    b.reposition_enemy(second, (6.689, 10.920));
    // Both enemies are in (11,7), heading left. The older one is slightly farther.
    assert_eq!(b.attack_candidates(0, None), [first, second]);
    assert!((b.remaining(first) - 6.695).abs() < 1e-5);
    assert_eq!(
        b.attack_candidates(0, Some(TargetPriority::NotBurst)),
        [first, second]
    );
    // Equal defense falls back to distance without the hatred filter's 0.1 gap.
    assert_eq!(
        b.attack_candidates(0, Some(TargetPriority::LowDef)),
        [second, first]
    );
    // Crossing a tenth changes priority even if the separation is under 0.1.
    b.reposition_enemy(second, (6.599, 10.920));
    b.search_blockees(0);
    assert_eq!(b.actors()[second].blocker(), Some(0));
    assert_eq!(b.attack_candidates(0, None), [second, first]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn exit_estimate_uses_four_way_cost_before_corner_smoothing() {
    let mut spec = crate::attack_field::board_spec(vec![defender(3)], "enemy_1007_slime", 10, 1);
    spec["stageId"] = json!("act3autochess_m02");
    let mut b = crate::attack_field::build_board(spec);
    step(&mut b, 30);
    let id = enemies(&b)[0];
    b.reposition_enemy(id, (6.446, 11.501));
    // (12,6) to (9,2) costs seven steps. The next direction is left,
    // so only the horizontal offset contributes, even before turning.
    let distance = b.remaining(id);
    assert!((distance - 7.446).abs() < 1e-5, "{distance}");

    // A flyer has a direct shot to the exit, but its hatred still uses
    // the four-way field, not the five-tile Euclidean distance.
    b.actor_mut(id).set_enemy_flight(true);
    b.reposition_enemy(id, (6., 12.));
    assert_eq!(b.remaining(id), 7.);
}

fn reverse_contacts(unit: serde_json::Value) -> (Battle, [usize; 3]) {
    let mut b = field(vec![unit], 10, 3);
    b.actor_mut(0).put(simcore_engine::engine::Buff::new(
        "test:block",
        json!({"blockCnt":3}),
    ));
    step(&mut b, 30);
    b.set_base_attack_range(0, Some(&[[0, 0], [0, 1], [0, -2]]));
    let ids = enemies(&b);
    let (older, newer, free) = (ids[0], ids[1], ids[2]);
    // Reverse spawn order. The unblocked enemy is closest to the exit.
    b.reposition_enemy(newer, (6.68, 9.));
    b.search_blockees(0);
    b.reposition_enemy(older, (6.15, 9.));
    b.search_blockees(0);
    b.reposition_enemy(free, (4., 9.));
    step(&mut b, 1);
    for j in [older, newer] {
        assert_eq!(b.actors()[j].blocker(), Some(0));
    }
    assert_eq!(b.actors()[free].blocker(), None);
    assert_eq!(b.actors()[0].blocked_enemies(), [newer, older]);
    assert!(b.unsorted_range_targets(0).contains(&free));
    (b, [newer, older, free])
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze_takes_contacts_in_order_before_filling_from_range() {
    let (mut b, held_first) = reverse_contacts(op("char_017_huang", 1, 6));
    assert_eq!(b.attack_candidates(0, None), held_first);
    assert_eq!(b.targets_filtered(0, false, false, false)[0], held_first[0]);
    b.set_base_attack_range(0, Some(&[[0, -2]]));
    assert_eq!(b.attack_candidates(0, None), held_first);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn leto_uses_direct_combat_before_ranged_attack_and_switches_selector_in_s2() {
    let (mut b, [newer, older, free]) = reverse_contacts(op("chess_char_1_16_b", 1, 6));
    assert_eq!(b.attack_candidates(0, None), [free, older, newer]);
    assert_eq!(b.targets_filtered(0, false, false, false)[0], newer);
    b.set_base_attack_range(0, Some(&[[0, -2]]));
    assert_eq!(b.attack_candidates(0, None), [free]);
    b.switch_attack_mode(0, 1);
    assert_eq!(b.attack_candidates(0, None), [newer, older, free]);
    b.switch_attack_mode(0, 0);
    assert_eq!(b.attack_candidates(0, None), [free]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rosa_uses_range_even_when_she_is_blocking() {
    let (mut b, [newer, older, free]) = reverse_contacts(op("char_197_poca", 1, 6));
    assert_eq!(b.attack_candidates(0, None), [free, older, newer]);
    assert_eq!(b.targets_filtered(0, false, false, false)[0], free);
    b.set_base_attack_range(0, Some(&[[0, -2]]));
    assert_eq!(b.attack_candidates(0, None), [free]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blemishine_s3_strikes_a_blocked_enemy_outside_her_range() {
    let mut b = field(vec![op("chess_char_3_12_a", 2, 6)], 10, 1);
    let enemy = enemies(&b)[0];
    cast(&mut b);
    step(&mut b, 12);
    assert!(b.actors()[0].active);
    assert_eq!(
        b.actors()[0].skill_definition().unwrap().id,
        "skchr_blemsh_3"
    );
    b.reposition_enemy(enemy, (5.30, 9.));
    b.search_blockees(0);
    step(&mut b, 1);
    assert_eq!(b.actors()[enemy].blocker(), Some(0));
    assert!(!b.body_in_current_range(0, enemy));
    assert!(b.unsorted_range_targets(0).is_empty());
    let hp = b.actors()[enemy].hp();
    step(&mut b, 60);
    assert!(b.actors()[0].active);
    assert!(b.actors()[enemy].hp() < hp);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn exit_estimate_follows_the_route_not_the_visible_motion() {
    // From (9,10) to (9,2), m02's walls make the ground route longer than eight steps.
    for (flying, status) in [(false, Status::Levitate), (true, Status::Groundbind)] {
        let mut spec =
            crate::attack_field::board_spec(vec![defender(3)], "enemy_1007_slime", 10, 1);
        spec["stageId"] = json!("act3autochess_m02");
        let mut b = crate::attack_field::build_board(spec);
        step(&mut b, 30);
        let id = enemies(&b)[0];
        b.actor_mut(id).set_enemy_flight(flying);
        b.reposition_enemy(id, (10., 9.));
        let distance = b.remaining(id);
        assert_eq!(distance == 8., flying);
        assert!(b.apply_status(None, id, StatusEvent::new(status, 1.)));
        assert_eq!(b.actors()[id].is_flying(), !flying);
        assert_eq!(b.remaining(id), distance, "{status:?}");
    }
}
