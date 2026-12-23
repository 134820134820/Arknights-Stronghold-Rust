use super::{helpers::hurt, *};
use simcore_engine::engine::EnemyShotTarget;
use simcore_model::math::hypot;
pub(super) fn read(_: AbilityInput<'_>) {}
#[derive(Debug)]
struct Dive(u64);
pub(super) const HOOKS: Hooks = Hooks {
    supports_child: true,
    attack_profile: Some(|_, _| EnemyAttackProfile {
        suppress: true,
        ..Default::default()
    }),
    tick_hidden: true,
    tick: Some(|b, i, _| {
        let e = &b.actors()[i];
        if e.content().get::<Dive>().is_some() || e.is_born() || e.displacement_active(b.time()) {
            return;
        }
        let reach = e.enemy_definition().unwrap().range_radius;
        let r = if reach == 0. { 1. } else { reach };
        let (x, y) = e.position();
        let target = (0..b.actors().len())
            .filter(|&j| b.enemy_can_target(i, j, true) && b.actors()[j].overlaps_circle(x, y, r))
            .min_by(|&j, &k| {
                let dist = |j: usize| {
                    let a = &b.actors()[j];
                    hypot(a.x - x, a.y - y)
                };
                dist(j).total_cmp(&dist(k))
            });
        let Some(t) = target else { return };
        let atk = e.attack();
        let mut f = Buff::new("ab:dive", Value::Null);
        f.flags = json!({"noMove":true,"untargetable":true,"invulnerable":true,"unblockable":true});
        b.actor_mut(i).put(f);
        let id = b.enemy_projectile(
            i,
            EnemyShotTarget::Homing(t),
            10.,
            true,
            move |b, target, x, y| {
                b.actor_mut(i).set_position((x, y));
                if let Some(j) = target {
                    hurt(b, Some(i), j, atk, DamageType::Phys);
                }
                b.kill_wave_actor(i, None);
            },
        );
        b.actor_mut(i).content_mut().insert(Dive(id));
        b.hooks_mut().on_tick.on_owned(i, 0, false, follow_shot);
    }),
    ..Hooks::EMPTY
};

fn follow_shot(b: &mut Battle, _: f64) {
    let i = b.hook_owner().unwrap();
    if !b.actors()[i].alive {
        return;
    }
    let id = b.actors()[i].content().get::<Dive>().unwrap().0;
    if let Some((x, y)) = b.enemy_projectile_position(id) {
        b.actor_mut(i).set_position((x, y));
    } else {
        b.kill_wave_actor(i, None);
    }
}
