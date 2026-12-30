use super::*;
use simcore_engine::engine::AttackType;

// Tiles per second of the homing projectile the shell rides.
const FLIGHT_SPEED: f64 = 0.45;

#[derive(Clone, Copy, Debug)]
pub(super) struct Target {
    pub row: i32,
    pub col: i32,
    pub boss: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    stun: f64,
    damage: f64,
    life: f64,
    supply_exempt: bool,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        stun: input.talent_or("killed.stun", 0.),
        damage: input.talent_or("killed.value", 0.),
        life: input.talent_or("killed.duration", 0.),
        supply_exempt: input.record["supplyExempt"] == true,
    }
}

fn pulse(b: &mut Battle, shell: usize, aim: Target, p: Params) {
    let targets: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|&(i, actor)| {
            let (r, c) = actor.tile();
            (r - aim.row).abs() <= 1
                && (c - aim.col).abs() <= 1
                && b.enemy_area_selectable(shell, i)
        })
        .map(|(i, _)| i)
        .collect();
    for target in targets {
        let mut hit = DamageEvent::classified(
            None, DamageType::Phys, p.damage,
            DamagePath::NotApplicable,
            AttackType::Splash,
        );
        hit.attribute_to(Some(aim.boss));
        hit.off_target = true;
        hit.ignore_select = true;
        hit.tags.extend(["enemyAbility", "helmShell"]);
        hit.on_applied(move |b, target, _| {
            if b.actors()[target].is_alive() && p.stun > 0. {
                b.status(aim.boss, target, Status::Stun, p.stun);
            }
        });
        b.deal_damage(target, hit);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| {
        let a = b.actor_mut(i);
        let p = ability.config::<Params>().unwrap();
        super::helpers::set_token_hits(a, p.supply_exempt);
        let mut guard = Buff::new("boss:shellGuard", Value::Null);
        // The shell cancels every hit it counts, and stays on the tile it falls on.
        guard.flags = json!({"noDisplace":true,"noMove":true,"hitCancel":true});
        guard.persist = true;
        a.put(guard);
    }),
    tick: Some(|b, i, ability| {
        let dt = b.dt();
        let a = b.actor_mut(i);
        let Some(&aim) = a.content().get::<Target>() else {
            return;
        };
        // The flight advances after the enemy movement phase.
        let step = FLIGHT_SPEED * dt;
        if !a.step_toward((f64::from(aim.col), f64::from(aim.row)), step) {
            return;
        }
        let p = *ability.config::<Params>().unwrap();
        if p.damage > 0. && p.life > 0. {
            pulse(b, i, aim, p);
            let mut left = p.life - 1.;
            if left > 1e-6 {
                b.schedule_periodic(Cadence::delayed(1.), None, move |b| {
                    pulse(b, i, aim, p);
                    left -= 1.;
                    left > 1e-6
                });
            }
        }
        b.kill_wave_actor(i, None);
    }),
    ..Hooks::EMPTY
};
