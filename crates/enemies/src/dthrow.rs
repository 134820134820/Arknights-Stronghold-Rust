use super::helpers::area_allies;
use super::*;
use simcore_engine::engine::{DamageEvent, EnemyShotTarget};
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
    after_attack: Some(|b, i, a, targets| {
        let atk = b.actors()[i].attack();
        let p = a.config::<Params>().unwrap();
        let (r, delay) = (p.radius, p.fuse);
        for &(j, _) in targets {
            let (x, y) = b.actors()[j].position();
            b.enemy_projectile(
                i,
                EnemyShotTarget::Point(x, y),
                12.,
                false,
                move |b, _, _, _| {
                    b.after_effect(delay, false, move |b| {
                        let area: Vec<_> = area_allies(b, i, x, y, r).collect();
                        for j in area {
                            let mut d = DamageEvent::new(Some(i), DamageType::Phys, atk);
                            d.can_dodge = false;
                            d.tags = vec!["enemyAbility", "shell"];
                            b.deal_damage(j, d);
                        }
                    });
                },
            );
        }
    }),
    death: Some(|b, i, a, _| {
        let (x, y) = b.actors()[i].position();
        let delay = a.config::<Params>().unwrap().delay;
        if delay > 0. {
            b.after_effect(delay, true, move |b| {
                b.spawn_deathrattle_child_at(i, x, y);
            });
        } else {
            b.spawn_deathrattle_child_at(i, x, y);
        }
    }),
    ..Hooks::EMPTY
};
