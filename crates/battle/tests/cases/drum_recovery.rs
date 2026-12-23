use crate::support;
use crate::trait_field::{advance, build, spec, unit};
use serde_json::json;

/// Skill points 黑键 (unit 0, carrying a 莱塔尼亚小鼓, no skill running) gains when a summon keyed `key` falls on the
/// tile in front of him. The summon reuses his own definition under that key.
fn drum_sp_from_summon(key: &str) -> f64 {
    let pack = support::pack();
    let mut carrier = unit(1, "chess_char_4_01_a", 10, 3, 0);
    carrier["items"] = json!(["chess_item_4_09_e_a"]);
    let spec = spec(json!([carrier]), json!({}));
    let mut b = build(pack, &spec);
    advance(&mut b, 0.5);
    let mut def = b.actors()[0].unit_content().unwrap().clone();
    def.id = key.into();
    def.skill = None;
    def.profile.no_attack = true;
    let t = b
        .spawn_token(
            std::rc::Rc::new(def),
            json!(key),
            Some(0),
            (10, 4),
            simcore_engine::engine::SummonPlacement::Tile,
        )
        .expect("summon placed");
    assert_eq!(b.actors()[t].key(), key);
    assert!(b.in_current_range(0, t));
    support::step(&mut b).unwrap();
    let before = b.actors()[0].skill_points();
    b.lose_hp(t, 1.0e9, None, &[]);
    assert!(!b.actors()[t].alive);
    b.actors()[0].skill_points() - before
}

// The drum's aura reaches only ordinary units. 黑键's 残响 cube counts as a trap or item and never
// carries the buff, so its fall gives the carrier no skill points.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn drum_ignores_a_trap_or_item_summon_falling_in_range() {
    let gained = drum_sp_from_summon("token_10024_ebnhlz_rcube");
    assert!(gained.abs() < 1e-9, "{gained}");
}

// Control: an ordinary summon still gives the drum's 2 SP.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn drum_still_counts_a_default_summon_falling_in_range() {
    let gained = drum_sp_from_summon("token_10012_rosmon_shield");
    assert!((gained - 2.).abs() < 1e-6, "{gained}");
}
