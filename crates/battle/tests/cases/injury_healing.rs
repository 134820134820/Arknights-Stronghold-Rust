use crate::operator_field::setup;
use simcore_engine::engine::DamageEvent;
use simcore_engine::unit_content::DamageType;

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn ulpianus_uses_larger_heal_at_half_health_after_damage() {
    let heals = [-1., 0., 1.].map(|delta| {
        let mut b = setup("chess_char_5_10_b", 0, 1, None, 1);
        let max = b.actors()[0].effective_max_hp();
        let hp = max * 0.5 + delta;
        b.deal_damage(0, DamageEvent::new(None, DamageType::True, max - hp));
        (b.actors()[0].hp() - hp).round() as i32
    });
    assert_eq!(heals, [192, 192, 120]);
}
