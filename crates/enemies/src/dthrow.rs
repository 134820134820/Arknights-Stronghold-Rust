use super::helpers::area_allies;
use super::*;
use simcore_engine::engine::EnemyShotTarget;
#[derive(Clone, Debug)]
pub(super) struct Params {
    delay: f64,
    fuse: f64,
    radius: f64,
}
pub(super) fn read(a: AbilityInput<'_>) -> Params {
    Params {
        delay: a.talent_or("Attack.delay", 1.),
        fuse: a.talent_or("Attack.attack@projectile_delay_time", 4.),
        // The shell's blast radius is 1 tile unless the data overrides it.
        radius: a.talent_or("Attack.attack@projectile_range", 1.),
    }
}
pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    prepare_strike: Some(|_, _, _, _, p| {
        p.defer_hit = true;
    }),
    after_attack: Some(|b, i, a, targets, _| {
        let shell_power = b.payload(i);
        let p = a.config::<Params>().unwrap();
        let (r, delay) = (p.radius, p.fuse);
        for &(j, _) in targets {
            let (x, y) = b.actors()[j].position();
            let shell = b.enemy_projectile(
                i,
                EnemyShotTarget::Point(x, y),
                8.,
                false,
                move |b, _, _, _| {
                    let atk = shell_power.attack(b);
                    let area: Vec<_> = area_allies(b, i, x, y, r).collect();
                    for j in area {
                        let mut d = shell_power.hit(b, DamageType::Phys, atk, DamagePath::Ranged, AttackType::Normal);
                        d.tags = vec!["enemyAbility", "shell"];
                        b.deal_damage(j, d);
                    }
                },
            );
            b.linger_projectile(shell, delay);
        }
    }),
    death: Some(|b, i, a, _| {
        let delay = a.config::<Params>().unwrap().delay;
        b.replace_on_tile(i, delay, 1, 0.1, false);
    }),
    ..Hooks::EMPTY
};
