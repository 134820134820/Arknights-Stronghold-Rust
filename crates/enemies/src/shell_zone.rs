// Shells that splash on impact and leave a burning zone.
use super::helpers::area_allies;
use simcore_engine::engine::{AttackType, OnExit};
use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> (f64, f64, f64) {
    (
        a.talent_or("ProjectileBoomRange.attack@projectile_range", 1.) * 1.5,
        a.talent_or("ProjectileBoomRange.attack@projectile_life_time", 0.),
        a.talent_or("ProjectileBoomRange.attack@value", 0.),
    )
}
fn area(b: &Battle, i: impl Into<Option<usize>>, x: f64, y: f64, r: f64) -> Vec<usize> {
    area_allies(b, i, x, y, r)
        .filter(|&j| !b.actors()[j].is_flying())
        .collect()
}
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..Default::default()
    }),
    splash: Some(|b, shot, kind, _| {
        let (x, y) = shot.point;
        for j in area(b, shot.source(b), x, y, 1.) {
            if Some(j) != shot.main_target() {
                helpers::shell_hit(b, shot, j, kind, AttackType::Normal);
            }
        }
    }),
    attached: Some(|b, i, j, a| {
        if !b.actors()[i].is_alive() {
            return;
        }
        let (r, life, amount) = *a.config::<(f64, f64, f64)>().unwrap();
        let (x, y) = b.actors()[j].position();
        b.periodic_ground(
            life,
            Cadence::delayed(1.),
            OnExit::Detach,
            move |b| area(b, i, x, y, r),
            move |b, t| {
                let mut hit = DamageEvent::classified(
                    Some(i), DamageType::Arts, amount,
                    DamagePath::NotApplicable,
                    AttackType::Buff,
                );
                hit.is_skill = true;
                hit.tags.extend(["enemyAbility", "burning"]);
                b.deal_damage(t, hit);
            },
        );
    }),
    ..Hooks::EMPTY
};
