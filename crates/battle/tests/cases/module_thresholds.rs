use crate::operator_field::{enemy, setup};
use crate::support;
use simcore_engine::unit_content::DamageType;

fn attacks_at_threshold(id: &str, module: &str, hp: f64) -> [i32; 3] {
    [-1., 0., 1.].map(|delta| {
        let mut b = setup(id, 0, 1, Some(module), 6);
        let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
        assert_eq!(b.actors()[target].effective_max_hp(), 100000.);
        b.actor_mut(target).set_current_hp(hp + delta);
        let mut hit = crate::support::ordinary_damage(Some(0), DamageType::Phys, 1000.);
        hit = b.unit_attack(0).bind(hit);
        hit.attack_type = simcore_engine::engine::AttackType::Normal;
        b.deal_damage(target, hit);
        (hp + delta - b.actors()[target].hp()).round() as i32
    })
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn bpipe_module_includes_exactly_forty_percent() {
    assert_eq!(
        attacks_at_threshold("char_222_bpipe", "uniequip_003_bpipe", 40000.),
        [1150, 1150, 1000]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn saga_module_includes_exactly_half_health() {
    assert_eq!(
        attacks_at_threshold("char_362_saga", "uniequip_003_saga", 50000.),
        [1150, 1150, 1000]
    );
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn exusiai_module_grants_calm_at_eighty_percent() {
    let calm = [-1., 0., 1.].map(|delta| {
        let mut b = setup("char_1041_angel2", 0, 1, Some("uniequip_002_angel2"), 1);
        let hp = b.actors()[0].effective_max_hp() * 0.8 + delta;
        // The gunslinger pays 1% of maximum HP just before the first sample.
        let drain = b.actors()[0].effective_max_hp() * 0.01;
        b.actor_mut(0).set_current_hp(hp + drain);
        for _ in 0..15 {
            assert!(!b.actors()[0].buffs().iter().any(|x| x.key == "angel2:calm"));
            support::step(&mut b).unwrap();
        }
        for _ in 0..16 {
            support::step(&mut b).unwrap();
        }
        let a = &b.actors()[0];
        assert_eq!(a.hp(), hp);
        a.buffs().iter().any(|x| x.key == "angel2:calm")
    });
    assert_eq!(calm, [false, true, true]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn module_gavial_half_hp_uses_the_toggle_tolerance() {
    let mut b = setup("char_1026_gvial2", 0, 1, Some("uniequip_003_gvial2"), 20);
    let j = enemy(&b);
    let hp = b.actors()[0].effective_max_hp();
    let amount = b.actors()[0].defense() + 500.;
    let losses = [0.49998, 0.499995, 0.5, 0.50002].map(|ratio| {
        b.actor_mut(0).set_current_hp(hp * ratio);
        support::step(&mut b).unwrap();
        b.deal_damage(0, crate::support::ordinary_damage(Some(j), DamageType::Phys, amount))
            .round() as i32
    });
    assert_eq!(losses, [500, 400, 400, 400]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn poncirus_block_stats_change_during_block_events() {
    let mut b = setup("chess_char_3_26_b", 0, 1, None, 10);
    let e = enemy(&b);
    let base = b.actors()[0].defense();
    b.reposition_enemy(e, (6., 9.));
    b.search_blockees(0);
    assert!(b.actors()[0].is_blocking());
    assert!(b.actors()[0].defense() > base);
    b.deal_damage(e, crate::support::ordinary_damage(None, DamageType::True, 1e9));
    assert!(!b.actors()[0].is_blocking());
    assert_eq!(b.actors()[0].defense(), base);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hellagur_speed_waits_for_quarter_second_samples() {
    let mut b = setup("chess_char_4_03_b", 0, 1, None, 1);
    let before = b.actors()[0].interval();
    b.actor_mut(0).set_current_hp(100.);
    crate::operator_field::advance(&mut b, 5);
    assert_eq!(b.actors()[0].interval(), before);
    crate::operator_field::advance(&mut b, 3);
    assert!(b.actors()[0].interval() < before);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hellagur_shelter_is_sampled_before_the_hit() {
    let mut b = setup("chess_char_4_03_b", 0, 1, Some("uniequip_002_helage"), 7);
    let hit = |b: &mut simcore_engine::engine::Battle| {
        b.deal_damage(0, crate::support::ordinary_damage(None, DamageType::Phys, b.actors()[0].defense() + 100.))
    };
    b.actor_mut(0).set_current_hp(600.);
    crate::operator_field::close(hit(&mut b), 100.);
    crate::operator_field::advance(&mut b, 3);
    crate::operator_field::close(hit(&mut b), 75.);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoshiguma_resistance_waits_for_quarter_second_samples() {
    let mut b = setup("char_1044_hsgma2", 0, 1, None, 1);
    let before = b.actors()[0].defenses().1;
    b.actor_mut(0).set_current_hp(100.);
    crate::operator_field::advance(&mut b, 5);
    assert_eq!(b.actors()[0].defenses().1, before);
    crate::operator_field::advance(&mut b, 3);
    assert!(b.actors()[0].defenses().1 > before);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn hoshiguma_module_and_spell_use_separate_clocks() {
    let mut b = setup("char_1044_hsgma2", 0, 1, Some("uniequip_002_hsgma2"), 1);
    let atk = b.actors()[0].attack();
    b.actor_mut(0).set_attack_timing(20., None);
    b.actor_mut(0).set_current_hp(100.);
    crate::operator_field::advance(&mut b, 1);
    crate::operator_field::close(b.actors()[0].attack(), atk);
    crate::operator_field::advance(&mut b, 3);
    crate::operator_field::close(b.actors()[0].attack(), 1.15 * atk);
    let e = enemy(&b);
    assert!(b.force_attack(0, Some(&[e]), false));
    crate::operator_field::close(b.actors()[0].attack(), 1.5 * atk);
}
