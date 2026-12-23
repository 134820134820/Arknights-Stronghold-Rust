use crate::attack_field::{cast, field, op, step};
use crate::summon_field::{hits, watch};
use simcore_engine::engine::Battle;

fn glow(skill: usize) -> Battle {
    let mut b = field(vec![op("char_377_gdglow", skill, 6)], 8, 1);
    cast(&mut b);
    step(&mut b, 50);
    assert!(b.actors()[0].active);
    watch(&mut b);
    b
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn goldenglow_keeps_body_shots_only_on_first_two_skills() {
    for skill in [2, 0, 1] {
        let mut b = glow(skill);
        step(&mut b, 180);
        let h = hits(&b);
        assert!(h.drone > 0 && h.extra == 0, "{skill} {h:?}");
        assert_eq!(h.body > 0, skill != 2, "{skill} {h:?}");
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn goldenglow_explosion_replaces_one_drone_hit() {
    for skill in [2, 0, 1] {
        let mut b = glow(skill);
        let count = if skill == 2 { 3 } else { 2 };
        for _ in 0..600 {
            let h = hits(&b);
            let total = h.blast + h.drone;
            step(&mut b, 1);
            let h = hits(&b);
            let delta = h.blast + h.drone - total;
            assert!(delta == 0 || delta == count, "{skill} {delta} {h:?}");
        }
        assert!(hits(&b).blast > 0 && hits(&b).drone > 0);
    }
}
