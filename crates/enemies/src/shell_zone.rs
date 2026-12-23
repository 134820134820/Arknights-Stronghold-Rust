// Shells that splash on impact and leave a burning zone.
use super::helpers::area_allies;
use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> (f64, f64, f64) {
    (
        a.talent_or("ProjectileBoomRange.attack@projectile_range", 1.) * 1.5,
        a.talent_or("ProjectileBoomRange.attack@projectile_life_time", 0.),
        a.talent_or("ProjectileBoomRange.attack@value", 0.),
    )
}
fn area(b: &Battle, i: usize, x: f64, y: f64, r: f64) -> Vec<usize> {
    area_allies(b, i, x, y, r)
        .filter(|&j| !b.actors()[j].is_flying())
        .collect()
}
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..Default::default()
    }),
    hit_out: Some(|b, i, j, _, event| {
        if !event.is_attack {
            return;
        }
        let (x, y) = b.actors()[j].position();
        for t in area(b, i, x, y, 1.) {
            if t != j {
                helpers::enemy_hit(b, Some(i), t, b.actors()[i].attack(), event.kind, &["splash"]);
            }
        }
    }),
    dealt: Some(|b, i, j, a, _, _| {
        let (r, mut life, amount) = *a.config::<(f64, f64, f64)>().unwrap();
        let (x, y) = b.actors()[j].position();
        b.every_effect(1., false, move |b| {
            for t in area(b, i, x, y, r) {
                helpers::enemy_hit(b, Some(i), t, amount, DamageType::Arts, &["burning"]);
            }
            life -= 1.;
            life > 1e-6
        });
    }),
    ..Hooks::EMPTY
};
