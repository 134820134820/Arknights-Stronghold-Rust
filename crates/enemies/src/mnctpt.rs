use super::helpers::{attack_event_pending, observe_attack_state};
use super::*;
use simcore_engine::engine::{EnemyShotTarget, NoTarget};
use simcore_model::{clip::playback_scale, projectile_flight::flight};
use std::{cell::Cell, rc::Rc};

const CLIP: f64 = 3.;
const COLLIDER: f64 = 3.;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    n: usize,
    interval: f64,
    radius: f64,
}
pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        n: input
            .talent_or("Attack.attack@times", 1.)
            .floor()
            .clamp(1., 100.) as usize,
        interval: input.talent_or("Attack.attack@hit_interval", 0.3),
        radius: COLLIDER * input.talent_or("Attack.attack@projectile_range", 0.5),
    }
}
#[derive(Debug, Clone)]
struct Aim {
    target: (usize, u32),
    last: Rc<Cell<(f64, f64)>>,
}
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        block_free: true,
        no_target: NoTarget::FireAtTile,
        ..Default::default()
    }),
    lock_targets: Some(|b, i, _, targets| {
        if let Some(&target) = targets.first() {
            let t = &b.actors()[target];
            let (row, col) = t.tile();
            let aim = Aim { target: (target, t.deployment()), last: Rc::new(Cell::new((col as f64, row as f64))) };
            b.actor_mut(i).content_mut().insert(aim);
        }
    }),
    prepare_strike: Some(|_, _, _, _, p| p.defer_hit = true),
    after_attack: Some(|b, i, a, _, attack| {
        let Some(aim) = b.actors()[i].content().get::<Aim>().cloned() else {
            return;
        };
        let Params { n, interval, radius } = *a.config::<Params>().unwrap();
        let e = &b.actors()[i];
        let started = b.time();
        let gap = interval * playback_scale(CLIP, None, Some(1.), e.interval(), e.slow_down());
        throw(b, i, &aim, radius, attack);
        for k in 1..n {
            let aim = aim.clone();
            b.after_effect(k as f64 * gap, false, move |b| {
                if attack_event_pending(&b.actors()[i], b.time(), started) {
                    throw(b, i, &aim, radius, attack);
                }
            });
        }
    }),
    tick_hidden: true,
    tick: Some(|b, i, _| {
        let now = b.time();
        observe_attack_state(b.actor_mut(i), now);
    }),
    ..Hooks::EMPTY
};

/// One stone at the target, or at the place it was last seen when it is gone. It strikes where it lands.
fn throw(b: &mut Battle, i: usize, aim: &Aim, radius: f64, attack: AttackCast) {
    let (target, deployment) = aim.target;
    let t = &b.actors()[target];
    let shot = if t.is_alive() && t.deployment() == deployment {
        aim.last.set(t.position());
        EnemyShotTarget::Homing(target)
    } else {
        let (x, y) = aim.last.get();
        EnemyShotTarget::Point(x, y)
    };
    let bolt = b.payload(i);
    b.enemy_projectile(i, shot, flight("projectile_enemy_mnctpt").speed, true, move |b, reached, x, y| {
        let primary = reached.filter(|&j| b.enemy_can_target(i, j, true));
        if let Some(j) = primary {
            stone(b, bolt, j, attack, false);
        }
        let area: Vec<_> = (0..b.actors().len())
            .filter(|&j| Some(j) != primary && b.enemy_area_selectable(i, j) && b.actors()[j].overlaps_circle(x, y, radius))
            .collect();
        for j in area {
            stone(b, bolt, j, attack, true);
        }
    });
}
fn stone(b: &mut Battle, bolt: simcore_engine::engine::Payload, j: usize, attack: AttackCast, splash: bool) {
    let mut dmg = attack.bind(bolt.hit(b, DamageType::Phys, bolt.attack(b), DamagePath::Ranged, AttackType::Normal));
    dmg.off_target = splash;
    dmg.tags.push("catapult:stone");
    b.deal_damage(j, dmg);
}
