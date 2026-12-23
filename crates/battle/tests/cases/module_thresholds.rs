use crate::operator_field::{enemy, setup};
use crate::support;
use simcore_engine::engine::DamageEvent;
use simcore_engine::unit_content::DamageType;

fn attacks_at_threshold(id: &str, module: &str, hp: f64) -> [i32; 3] {
    [-1., 0., 1.].map(|delta| {
        let mut b = setup(id, 0, 1, Some(module), 6);
        let target = b.actors().iter().position(|a| a.is_enemy()).unwrap();
        assert_eq!(b.actors()[target].effective_max_hp(), 100000.);
        b.actor_mut(target).set_current_hp(hp + delta);
        let mut hit = DamageEvent::new(Some(0), DamageType::Phys, 1000.);
        hit.is_attack = true;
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
        b.actor_mut(0).set_current_hp(hp);
        for _ in 0..15 {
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
        b.deal_damage(0, DamageEvent::new(Some(j), DamageType::Phys, amount))
            .round() as i32
    });
    assert_eq!(losses, [500, 400, 400, 400]);
}
