use crate::equipment_field::{enemy, setup, start};
use crate::support;
use serde_json::json;
use simcore_engine::engine::SkillActivation;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn entelechia_candle_filters_skipped_damage_by_source() {
    use simcore_engine::engine::{SpGainOptions, SpSource};
    let mut spec = setup("chess_char_5_16_b", &[]);
    spec["players"][0]["units"][0]["skillIndex"] = json!(2);
    let mut b = start(&spec);
    let original = enemy(&b);
    b.gain_skill_points(0, 200., SpSource::Init, SpGainOptions::IGNORE_LOCK);
    assert!(b.activate_ready_skill(0, SkillActivation::StoredCharge));
    for _ in 0..50 {
        support::step(&mut b).unwrap();
    }
    let candle = b
        .actors()
        .iter()
        .position(|a| a.buffs().iter().any(|x| x.key == "etlchi:candle"))
        .unwrap();
    let before = b.actors()[candle].hp();
    assert_eq!(b.apply_skipped_loss(candle, 100., Some(original), &[]), 0.);
    assert_eq!(b.apply_skipped_loss(candle, 100., None, &[]), 0.);
    assert_eq!(b.actors()[candle].hp(), before);
    assert_eq!(b.apply_skipped_loss(candle, 100., Some(0), &[]), 100.);
    assert_eq!(b.apply_skipped_loss(original, 100., Some(0), &[]), 100.);
}
