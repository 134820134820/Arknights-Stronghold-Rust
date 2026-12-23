use crate::attack_field::{cast, field, op, step};
use crate::summon_field::enemies;
use serde_json::json;
use simcore_engine::engine::Battle;

fn dragons(b: &Battle) -> Vec<(i32, i32)> {
    b.actors()
        .iter()
        .filter(|a| a.alive && a.key() == "token_10015_dusk_drgn")
        .map(|a| a.tile())
        .collect()
}

fn dusk(skill: usize, y: bool) -> Battle {
    let mut u = op("chess_char_6_17_b", skill, 6);
    u["moduleId"] = json!(if y { "uniequip_003_dusk" } else { "none" });
    field(vec![u], 8, 1)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dusk_s3_renews_only_the_dragon_on_the_hit_tile() {
    let mut b = dusk(2, false);
    cast(&mut b);
    step(&mut b, 165);
    let first = dragons(&b);
    assert_eq!(first.len(), 1);
    let j = enemies(&b)[0];
    let (x, y) = b.actors()[j].position();
    b.actor_mut(j).set_position((x, y + 1.));
    step(&mut b, 160);
    assert_eq!(dragons(&b).len(), 2, "{:?}", dragons(&b));
    assert!(dragons(&b).contains(&first[0]));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dusk_y_first_attack_summons_two() {
    for y in [false, true] {
        let mut b = dusk(0, y);
        step(&mut b, 60);
        assert_eq!(dragons(&b).len(), if y { 2 } else { 1 });
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn dusk_s3_overlay_refreshes_the_existing_freeling_lifetime() {
    for skill in [0, 2] {
        let mut b = dusk(skill, false);
        if skill == 2 {
            cast(&mut b);
        }
        step(&mut b, 85);
        let original = b
            .actors()
            .iter()
            .position(|a| a.key() == "token_10015_dusk_drgn" && a.alive)
            .unwrap();
        let generation = b.actors()[original].deployment();
        step(&mut b, 760);
        assert_eq!(b.actors()[original].alive, skill == 2);
        assert_eq!(b.actors()[original].deployment(), generation);
    }
}
