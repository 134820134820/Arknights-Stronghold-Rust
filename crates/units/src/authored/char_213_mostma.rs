use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, DamageEvent, PushDirection, Grant};
use std::collections::HashSet;

pub(super) const SKILLS: &[&str] = &["skcom_atk_up[3]", "skchr_mostma_2", "skchr_mostma_3"];

// Seconds between aura refreshes, and the lifetime of each refreshed buff.


const SP_AURA: &str = "aura:spRecovery";

#[derive(Clone, Copy, Debug)]
struct Mostima {
    sp_recovery: f64,
    personal_sp: f64,
    slow: f64,
    global_slow: f64,
    slow_scale: f64,
    time_lock_scale: f64,
    push_force: f64,
}

#[derive(Debug, Default)]
struct TimeLock {
    /// Seconds to the next damage, from the spell on.
    wait: f64,
    done: bool,
    locked: HashSet<usize>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    if let Some(g) = grid(&d["moduleRange"]) {
        u.range = g;
    }
    let mut slow_scale = 1.;
    match s.id.as_str() {
        "skchr_mostma_2" => {}
        "skchr_mostma_3" => {
            attack_bonus(s, bb);
            s.range = grid(&d["skill"]["rangeGrid"]);
            s.attack.all_in_range = true;
            s.attack.projectile = Some(Projectile::None);
            s.attack.splash_radius = Some(0.);
            slow_scale = n(bb, "talent_scale", 3.);
        }
        _ => attack_bonus(s, bb),
    }
    let talents = &d["talents"];
    u.install_owned_hooks = Some(install_mostima);
    u.kit_config = Some(std::sync::Arc::new(Mostima {
        personal_sp: n(&talents[0]["bb"], "mostma_003_t[self].sp_recovery_per_sec", 0.),
        sp_recovery: n(&talents[0]["bb"], "sp_recovery_per_sec", 0.4),
        global_slow: n(&talents[1]["bb"], "mostma_e_t_2[global].move_speed", 0.),
        slow: n(&talents[1]["bb"], "move_speed", -0.15),
        slow_scale,
        time_lock_scale: n(bb, "atk_scale", 1.),
        push_force: n(bb, "attack@force", n(bb, "force", 0.)),
    }));
    Ok(())
}

fn enemies_on_range(b: &Battle, i: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(j, a)| {
            a.is_enemy() && a.is_alive() && !a.is_hidden() && b.body_in_current_range(i, *j)
        })
        .map(|(j, _)| j)
        .collect()
}

fn sp_aura(b: &mut Battle, i: usize, c: Mostima) {
    let source = &b.actors()[i];
    let on = source.is_alive() && !source.is_hidden();
    let owner = source.field_seat();
    let all = 0..b.actors().len();
    b.lease_strongest_by(
        all,
        SP_AURA,
        i,
        |b, j| {
            let a = &b.actors()[j];
            // Reading an ally as a target reads its stats first.
            let casts = on
                && a.is_alive()
                && !a.is_enemy()
                && !a.device
                && a.field_seat() == owner
                && (j == i || !a.is_isolated())
                && a.profession() == Some("CASTER");
            casts.then(|| if j == i { c.personal_sp.max(c.sp_recovery) } else { c.sp_recovery })
        },
        |_, _, value| json!({"spRecoveryFlat": value}),
    );
}

fn slow_aura(b: &mut Battle, i: usize, c: Mostima) {
    let a = &b.actors()[i];
    let on = a.is_alive() && !a.is_hidden();
    let scale = if a.active { c.slow_scale } else { 1. };
    let all = 0..b.actors().len();
    // Local and global auras are one effect, and so are two 莫斯提马. S3 only amplifies the local one. The first one
    // stays; only her module with the global aura ranks it by the slow.
    let grant = |slow: f64| {
        if c.global_slow != 0. { Grant::ranked(slow, slow.abs()) } else { Grant::unranked(slow) }
    };
    b.lease_strongest_by(
        all,
        "mostma:slow",
        i,
        |b, j| {
            let e = &b.actors()[j];
            if !on || !e.is_enemy() || !e.is_alive() || e.is_hidden() {
                None
            } else if b.body_in_current_range(i, j) {
                Some(grant(c.slow * scale))
            } else {
                (c.global_slow != 0.).then(|| grant(c.global_slow))
            }
        },
        |_, _, slow| json!({"moveMul": (1. + slow).max(0.)}),
    );
}

/// S2: nothing before the strike; from it on the stun, and the damage on the strike itself and every second
/// after, as long as the cast has more than 1 s left.
fn time_lock_tick(b: &mut Battle, i: usize, scale: f64) {
    let dt = b.dt();
    if b.actors()[i].spell_pending() {
        return;
    }
    let left = b.actors()[i].time_left;
    for j in enemies_on_range(b, i) {
        if b.actor_mut(i)
            .content_mut()
            .get_or_default::<TimeLock>()
            .locked
            .insert(j)
        {
            b.status(i, j, Status::Stun, left.max(0.01));
        }
    }
    let clock = b.actor_mut(i).content_mut().get_or_default::<TimeLock>();
    clock.wait -= dt;
    if clock.done || clock.wait > 1e-9 {
        return;
    }
    clock.wait = 1.;
    clock.done = left <= 1.;
    for j in enemies_on_range(b, i) {
        let mut hit = DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].s.atk * scale);
        hit.is_skill = true;
        hit.tags = vec!["skill", "timeLock"];
        b.deal_damage(j, hit);
    }
}

fn install_mostima(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Mostima>().unwrap();
    let skill = b.actors()[i].skill_definition().unwrap().id.as_str();
    let second = skill == "skchr_mostma_2";
    let third = skill == "skchr_mostma_3";
    b.hold_aura_on(i, Watch::ANYONE, move |b| {
        sp_aura(b, i, c);
        slow_aura(b, i, c);
    });
    let h = b.hooks_mut();
    if second {
        h.on_skill_open.on_owned(i, 0, false, |b, i, s| {
            if b.hook_owner() == Some(i) && s.id == "skchr_mostma_2" {
                *b.actor_mut(i).content_mut().get_or_default::<TimeLock>() = TimeLock::default();
            }
        });
        h.on_skill_tick.on_owned(i, 0, false, |b, i, s| {
            if b.hook_owner() == Some(i) && s.id == "skchr_mostma_2" {
                let scale = b.actors()[i]
                    .unit_config::<Mostima>()
                    .unwrap()
                    .time_lock_scale;
                time_lock_tick(b, i, scale);
            }
        });
    }
    if third {
        h.on_main_attack_hit
            .on_owned(i, 0, false, |b, i, j, impact| {
                if b.hook_owner() == Some(i) && impact.is_skill() {
                    let force = b.actors()[i].unit_config::<Mostima>().unwrap().push_force;
                    b.push_enemy(i, j, force, PushDirection::Away, false);
                }
            });
    }
}
