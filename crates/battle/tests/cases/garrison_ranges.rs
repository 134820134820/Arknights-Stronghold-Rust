//! The ranges of the garrison auras, which no range bonus extends.
use crate::support;
use crate::trait_field::{advance, build, cast, spec, unit, wait_enemies};
use serde_json::json;
use simcore_engine::engine::{Attr, Battle, Buff, StatusEvent};
use simcore_model::combat::{DamageType, Status};

/// `chess` on (10,3) facing right with one enemy on `tile`, its skill cast when `live`.
fn field(chess: &str, skill: usize, bond: &str, tile: [i32; 2], live: bool) -> (Battle, usize) {
    let mut spec = spec(
        json!([unit(1, chess, 10, 3, skill)]),
        json!({(bond): {"active": true, "tier": 1, "count": 3, "layers": 0}}),
    );
    spec["routes"][0]["start"] = json!(tile);
    spec["spawns"][0]["count"] = json!(1);
    let mut b = build(support::pack(), &spec);
    let enemy = wait_enemies(&mut b, 1)[0];
    if live {
        cast(&mut b, 0);
        advance(&mut b, 1.5);
        assert!(b.actors()[0].active, "{chess} skill {skill} ended");
    }
    (b, enemy)
}

fn layers(b: &Battle, bond: &str) -> f64 {
    b.field_effects(0).layer_gains()[bond].as_f64().unwrap_or(0.)
}

fn kill_layers(chess: &str, skill: usize, bond: &str, tile: [i32; 2], live: bool) -> f64 {
    let (mut b, enemy) = field(chess, skill, bond, tile, live);
    b.knock_out(enemy);
    layers(&b, bond)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_root_trait_keeps_the_base_range_while_the_skill_reaches_further() {
    // 纯烬艾雅法拉 garrison_10 (at_root), base 3-17, S3 heals the whole field
    let kill = |col, live| kill_layers("chess_char_5_01_a", 2, "lethaniaShip", [10, col], live);
    assert_eq!([kill(6, false), kill(7, false)], [2., 0.]);
    assert_eq!([kill(6, true), kill(7, true)], [2., 0.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_mode_trait_takes_the_range_of_the_skill() {
    // 遥 garrison_113 (no at_root): base y-6, S3 y-8 adds the third tile ahead
    let kill = |skill, col, live| kill_layers("chess_char_6_11_a", skill, "docShip", [10, col], live);
    assert_eq!([kill(2, 5, false), kill(2, 6, false)], [1., 0.]);
    assert_eq!([kill(2, 5, true), kill(2, 6, true), kill(2, 7, true)], [1., 1., 0.]);
    // S2 has no range of its own
    assert_eq!([kill(1, 5, true), kill(1, 6, true)], [1., 0.]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_mode_trait_ignores_a_reach_that_is_not_the_skills_range() {
    // 远牙 S3 shoots along her whole row, but the skill has no range of its own: garrison_70 stays on 3-9
    let counted = |col| {
        let mut spec = spec(
            json!([unit(1, "chess_char_4_12_a", 10, 1, 2), unit(2, "chess_char_1_06_a", 11, 2, 0)]),
            json!({}),
        );
        spec["routes"][0]["start"] = json!([10, col]);
        spec["spawns"][0]["count"] = json!(1);
        let mut b = build(support::pack(), &spec);
        let enemy = wait_enemies(&mut b, 1)[0];
        cast(&mut b, 0);
        advance(&mut b, 0.5);
        assert!(b.actors()[0].active && b.in_current_range(0, enemy));
        b.in_garrison_range(0, enemy, false)
    };
    assert!(counted(5));
    assert!(!counted(9));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn range_extension_does_not_widen_a_trait() {
    // 地灵 garrison_01, y-2
    let (mut b, enemy) = field("chess_char_1_19_a", 0, "lethaniaShip", [10, 6], false);
    b.actor_mut(0).put(Buff::stats("range", [(Attr::RangeExtend, 1.)]));
    advance(&mut b, 0.1);
    assert!(b.in_current_range(0, enemy));
    b.knock_out(enemy);
    assert_eq!(layers(&b, "lethaniaShip"), 0.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn saintly_pramanix_layers_use_the_base_range_and_her_sp_the_skills() {
    // 圣聆初雪: garrison_229 (at_root) gives layers, garrison_155 (no at_root) SP; base x-1, S3 x-2
    let freeze = |tile| {
        let (mut b, enemy) = field("chess_char_5_07_a", 2, "kjeragShip", tile, true);
        b.apply_status(Some(0), enemy, StatusEvent::new(Status::Freeze, 1.));
        (layers(&b, "kjeragShip"), b.in_garrison_range(0, enemy, false))
    };
    assert_eq!(freeze([10, 5]), (1., true));
    assert_eq!(freeze([11, 5]), (0., true));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn blaze_counts_bursts_in_her_base_range_during_s3() {
    // 烛煌 garrison_41 (at_root): base 3-1, S3 4-11
    let burst = |col| {
        let (mut b, enemy) = field("chess_char_6_02_a", 2, "yanShip", [10, col], true);
        let before = layers(&b, "yanShip");
        burn(&mut b, enemy);
        layers(&b, "yanShip") - before
    };
    assert_eq!([burst(6), burst(7)], [1., 0.]);
}

fn burn(b: &mut Battle, enemy: usize) {
    let mut gauge = crate::support::ordinary_damage(Some(0), DamageType::Element, 5000.);
    gauge.element = Some("burn");
    b.deal_damage(enemy, gauge);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn around_eight_takes_in_the_carriers_own_tile() {
    let near = |chess, bond, at: Option<(f64, f64)>| {
        let (mut b, enemy) = field(chess, 0, bond, [10, 7], false);
        if let Some(at) = at {
            b.actor_mut(enemy).set_position(at);
        }
        (b, enemy)
    };
    // 佩佩 garrison_49: an enemy stunned on her tile, beside her, out of reach, and she herself
    let stun = |at, herself: bool| {
        let (mut b, enemy) = near("chess_char_5_06_a", "sargonShip", at);
        let target = if herself { 0 } else { enemy };
        let source = if herself { enemy } else { 0 };
        b.apply_status(Some(source), target, StatusEvent::new(Status::Stun, 1.));
        layers(&b, "sargonShip")
    };
    assert_eq!([stun(Some((3., 10.)), false), stun(Some((4., 10.)), false), stun(None, false)], [1., 1., 0.]);
    assert_eq!(stun(None, true), 1.);
    // 余 garrison_38
    let burst = |at| {
        let (mut b, enemy) = near("chess_char_4_07_a", "yanShip", at);
        burn(&mut b, enemy);
        layers(&b, "yanShip")
    };
    assert_eq!([burst(Some((3., 10.))), burst(Some((4., 10.))), burst(None)], [1., 1., 0.]);
}
