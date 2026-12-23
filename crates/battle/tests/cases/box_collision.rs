use crate::attack_field::{board_spec, build_board, defender, op, scenario, step};
use crate::summon_field::enemies;
use serde_json::json;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn rectangular_boss_circle_contact_uses_offset_and_nearest_corner() {
    // acduml_2 is 4.95 x 2.95 centred one column and one row off its origin.
    let b = scenario(vec![defender(5)], "enemy_9021_acduml_2", 8, 1);
    let a = &b.actors()[enemies(&b)[0]];
    let (x, y) = a.position();
    assert!(a.overlaps_circle(x + 4.45, y + 1., 1.));
    assert!(!a.overlaps_circle(x + 4.5, y + 1., 1.));
    assert!(!a.overlaps_circle(x - 2.45, y + 1., 0.5));
    assert!(a.overlaps_circle(x + 4.15, y + 3.15, 1.));
    assert!(!a.overlaps_circle(x + 4.25, y + 3.25, 1.));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn armor_trigger_extends_grid_index_without_adding_occupied_tiles() {
    use simcore_engine::engine::{EnemyTiles, TileCoverage};
    let mut b = scenario(vec![defender(5)], "enemy_9027_acfnca", 8, 1);
    let j = enemies(&b)[0];
    // Isolate the spatial index from the plate's initial untargetable state.
    b.actor_mut(j).remove("reg:hold");
    b.reposition_enemy(j, (7., 10.));
    step(&mut b, 2);
    let query = |row, coverage| {
        b.enemies_on_tiles(EnemyTiles::Field(&[(row, 7)]), coverage, true)
            .contains(&j)
    };
    assert!(query(10, TileCoverage::Collider));
    assert!(query(11, TileCoverage::Collider));
    assert!(!query(12, TileCoverage::Collider));
    assert!(!query(11, TileCoverage::Occupied));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn sandstorm_hits_box_corner_but_not_beyond_it() {
    let key = "enemy_1509_mousek";
    let mut spec = board_spec(
        vec![op("char_103_angel", 0, 4), defender(5), defender(6)],
        key,
        9,
        1,
    );
    // Bring the first storm forward from 60 s and isolate it from DriftSand.
    spec["enemyOverrides"][key]["skills"] = json!([{
        "prefabKey": "SandStorm", "initCooldown": 2, "cooldown": 25,
        "bb": {"atk": -0.7, "duration": 15, "damage": 70}
    }]);
    let mut b = build_board(spec);
    step(&mut b, 16);
    assert!(b.actors()[0].max_hp() < b.actors()[1].max_hp());
    for (i, offset) in [0., 1.65, 1.7].into_iter().enumerate() {
        b.actor_mut(i).set_position((6. + offset, 9. + offset));
        b.actor_mut(i).set_no_attack(true);
    }
    let before = [0, 1, 2].map(|i| b.actors()[i].attack());
    for _ in 0..420 {
        step(&mut b, 1);
        if b.actors()[0].attack() < before[0] {
            break;
        }
    }
    let after = [0, 1, 2].map(|i| b.actors()[i].attack());
    assert!(after[0] < before[0], "{before:?} -> {after:?}");
    assert_eq!(after[2], before[2]);
    assert!(after[1] < before[1], "{before:?} -> {after:?}");
}
