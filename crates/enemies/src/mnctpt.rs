use super::*;
use simcore_engine::engine::{AttackType, DamageEvent};
use std::{cell::Cell, rc::Rc};
#[derive(Debug)]
pub(super) struct Params {
    n: usize,
    interval: f64,
    radius: f64,
    bound: f64,
}
pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        n: input
            .talent_or("Attack.attack@times", 1.)
            .floor()
            .clamp(1., 100.) as usize,
        interval: input.talent_or("Attack.attack@hit_interval", 0.3),
        radius: input.talent_or("Attack.attack@projectile_range", 0.5),
        bound: input.talent_or("Attack.attack@offset_bound", 3.).max(0.),
    }
}
#[derive(Debug, Clone)]
struct Aim {
    target: usize,
    last: Rc<Cell<(f64, f64)>>,
}
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        block_free: true,
        ..Default::default()
    }),
    prepare_strike: Some(|b, i, _, targets, p| {
        p.defer_hit = true;
        if let Some(&target) = targets.first() {
            let last = Rc::new(Cell::new(b.actors()[target].position()));
            b.actor_mut(i).content_mut().insert(Aim { target, last });
        }
    }),
    after_attack: Some(|b, i, a, _| {
        let Some(aim) = b.actors()[i].content().get::<Aim>().cloned() else {
            return;
        };
        let p = a.config::<Params>().unwrap();
        let in_play = b.actors()[i]
            .buffs()
            .iter()
            .any(|f| f.key == "inPlay" || f.flags["inPlay"] == true);
        for n in 0..p.n {
            let aim = aim.clone();
            let (r, bound) = (if in_play { p.radius } else { 1.5 }, p.bound);
            let fire = move |b: &mut Battle| {
                let target = aim.target;
                if b.actors()[target].is_alive() {
                    aim.last.set(b.actors()[target].position());
                }
                let (mut x, mut y) = aim.last.get();
                let mut primary = None;
                if in_play {
                    x += (b.rng_draw() * 2. - 1.) * bound;
                    y += (b.rng_draw() * 2. - 1.) * bound;
                } else if b.enemy_can_target(i, target, true) {
                    stone(b, i, target, false);
                    primary = Some(target);
                }
                let area: Vec<_> = (0..b.actors().len())
                    .filter(|&j| {
                        Some(j) != primary
                            && b.enemy_area_selectable(i, j)
                            && b.actors()[j].body_near(x, y, r)
                    })
                    .collect();
                for j in area {
                    stone(b, i, j, true);
                }
            };
            if n == 0 || p.interval <= 0. {
                fire(b);
            } else {
                b.after_effect(n as f64 * p.interval, false, fire);
            }
        }
    }),
    ..Hooks::EMPTY
};
fn stone(b: &mut Battle, i: usize, j: usize, splash: bool) {
    let mut dmg = DamageEvent::new(Some(i), DamageType::Phys, b.actors()[i].attack());
    dmg.is_attack = true;
    if splash {
        dmg.attack_type = AttackType::Splash;
    }
    dmg.tags.push("catapult:stone");
    b.deal_damage(j, dmg);
}
