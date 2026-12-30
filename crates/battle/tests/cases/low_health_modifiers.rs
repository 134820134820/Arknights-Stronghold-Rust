use crate::health_field::{held, setup, silent_to, step};
use simcore_engine::engine::{Battle};
use simcore_model::combat::DamageType;

fn module_speed(id: &str, module: Option<&str>, key: &str) {
    let (mut b, _) = setup(id, 0, module, "enemy_1007_slime");
    assert!(held(&b, 0, key), "module missing {id}");
    silent_to(&mut b, 0, 0.49);
    step(&mut b, 2);
    assert!(!held(&b, 0, key), "{id} stale speed");
    let half = b.actors()[0].max_hp() * 0.5;
    b.actor_mut(0).set_current_hp(half);
    step(&mut b, 2);
    assert!(held(&b, 0, key), "{id} at half");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn speed_mountain() {
    module_speed("chess_char_4_19_b", None, "f12yin:module");
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn speed_chongyue() {
    module_speed(
        "char_2024_chyue",
        Some("uniequip_003_chyue"),
        "trait:chyue:aspd",
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn speed_demetr() {
    module_speed("chess_char_5_13_b", None, "trait:demetr:aspd");
}

fn physical_cut(id: &str, module: Option<&str>) {
    let (mut b, e) = setup(id, 0, module, "enemy_1007_slime");
    if id == "char_017_huang" {
        // Y module's first emergency heal also triggers at half. Spend it and let the lock expire.
        silent_to(&mut b, 0, 0.5);
        step(&mut b, 281);
        assert!(b.actors()[0].hp_ratio() > 0.95);
    }
    let hit = |b: &mut Battle| {
        let raw = b.actors()[0].defense() + 200.;
        let hp = b.actors()[0].hp();
        b.deal_damage(0, crate::support::ordinary_damage(Some(e), DamageType::Phys, raw));
        hp - b.actors()[0].hp()
    };
    let full = hit(&mut b);
    assert!(full > 0. && full < 199., "{id} missing module {full}");
    let half_hp = b.actors()[0].max_hp() / 2.;
    b.actor_mut(0).set_current_hp(half_hp);
    step(&mut b, 2);
    let half = hit(&mut b);
    assert!((half - full).abs() < 1e-6, "{id} half {half} full {full}");
    if id.starts_with("char_") {
        let next = hit(&mut b);
        assert!((next - half).abs() < 1e-6, "{id} changed between hits");
    }
    step(&mut b, 2);
    let low = hit(&mut b);
    assert!(
        low > full,
        "{id} {full} {half} {low} hp {}",
        b.actors()[0].hp_ratio()
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cut_estelle() {
    physical_cut("chess_char_1_02_b", None);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cut_blaze() {
    physical_cut("char_017_huang", Some("uniequip_003_huang"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cut_gavial() {
    physical_cut("char_1026_gvial2", Some("uniequip_003_gvial2"));
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn cut_blaze_penetration() {
    let (mut b, _) = setup(
        "char_017_huang",
        0,
        Some("uniequip_003_huang"),
        "enemy_1007_slime",
    );
    silent_to(&mut b, 0, 0.5);
    step(&mut b, 281);
    assert!(held(&b, 0, "talent:huang:defPen"));
    let half = b.actors()[0].max_hp() / 2.;
    b.actor_mut(0).set_current_hp(half);
    step(&mut b, 2);
    assert!(held(&b, 0, "talent:huang:defPen"), "at half");
    silent_to(&mut b, 0, 0.4);
    step(&mut b, 2);
    assert!(!held(&b, 0, "talent:huang:defPen"));
}
