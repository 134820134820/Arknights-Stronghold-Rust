use crate::operator_field::setup;
use simcore_engine::unit_content::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpianus_heals_before_the_hit_by_the_health_he_had() {
    let field = || setup("chess_char_5_10_b", 0, 1, None, 1);
    let max = field().actors()[0].effective_max_hp();
    for (hp, damage, left) in [
        (max, 100., max - 100.),
        (max * 0.5 + 1., 300., max * 0.5 + 1. + 120. - 300.),
        (max * 0.5 - 1., 300., max * 0.5 - 1. + 192. - 300.),
        (100., 200., 92.),
    ] {
        let mut b = field();
        b.actor_mut(0).set_current_hp(hp);
        b.deal_damage(0, crate::support::ordinary_damage(None, DamageType::True, damage));
        assert!((b.actors()[0].hp() - left).abs() < 1e-6, "{hp} - {damage}: {}", b.actors()[0].hp());
        assert!(b.actors()[0].is_alive());
    }
}
