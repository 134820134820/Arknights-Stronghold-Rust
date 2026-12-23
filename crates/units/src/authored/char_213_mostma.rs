use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, DamageEvent, PushDirection};
use std::{collections::HashSet, rc::Rc};

pub(super) const SKILLS: &[&str] = &["skcom_atk_up[3]", "skchr_mostma_2", "skchr_mostma_3"];

// Seconds between aura refreshes, and the lifetime of each refreshed buff.
const AURA_PERIOD: f64 = 0.2;
const AURA_DURATION: f64 = 0.25;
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
    elapsed: f64,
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
    u.kit_config = Some(Rc::new(Mostima {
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
    if !source.is_alive() || source.is_hidden() {
        return;
    }
    let owner = source.field_seat();
    // Living allies of the same player, without devices or isolated allies.
    let allies: Vec<_> = (0..b.actors().len())
        .filter(|&j| {
            let a = &b.actors()[j];
            a.is_alive()
                && !a.is_enemy()
                && !a.device
                && a.field_seat() == owner
                && (j == i || !a.is_isolated())
        })
        .collect();
    for j in allies {
        let a = &b.actors()[j];
        if a.profession() != Some("CASTER") {
            continue;
        }
        let value = if j == i { c.personal_sp.max(c.sp_recovery) } else { c.sp_recovery };
        if a.buffs().iter().any(|buff| {
            buff.key == SP_AURA
                && buff
                    .source
                    .is_some_and(|source| source != i && b.actors()[source].is_alive())
                && n(buff.mods(), "spRecoveryFlat", 0.) > value
        }) {
            continue;
        }
        let mut buff = Buff::new(SP_AURA, json!({"spRecoveryFlat": value}));
        buff.source = Some(i);
        buff.left = AURA_DURATION;
        b.actor_mut(j).put(buff);
    }
}

fn slow_aura(b: &mut Battle, i: usize, c: Mostima) {
    let a = &b.actors()[i];
    if !a.is_alive() || a.is_hidden() {
        return;
    }
    let scale = if a.active { c.slow_scale } else { 1. };
    let key = format!("mostma:slow:{}", i + 1);
    // Local and global auras share the same override key. S3 only amplifies the local one.
    for j in 0..b.actors().len() {
        let e = &b.actors()[j];
        if !e.is_enemy() || !e.is_alive() || e.is_hidden() {
            continue;
        }
        let slow = if b.body_in_current_range(i, j) {
            c.slow * scale
        } else if c.global_slow != 0. {
            c.global_slow
        } else {
            continue;
        };
        let mut buff = Buff::new_status(&key, json!({"moveMul": (1. + slow).max(0.)}));
        buff.left = AURA_DURATION;
        b.actor_mut(j).put(buff);
    }
}

fn time_lock_tick(b: &mut Battle, i: usize, scale: f64) {
    if !b.actors()[i].spell_pending() {
        let duration = b.actors()[i].time_left.max(0.01);
        for j in enemies_on_range(b, i) {
            if b.actor_mut(i)
                .content_mut()
                .get_or_default::<TimeLock>()
                .locked
                .insert(j)
            {
                b.status(i, j, Status::Stun, duration);
            }
        }
    }
    let clock = b.actor_mut(i).content_mut().get_or_default::<TimeLock>();
    clock.elapsed += DT;
    if clock.elapsed + 1e-9 >= 1. {
        clock.elapsed -= 1.;
        for j in enemies_on_range(b, i) {
            let mut hit = DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].s.atk * scale);
            hit.is_skill = true;
            hit.tags = vec!["skill", "timeLock"];
            b.deal_damage(j, hit);
        }
    }
}

fn install_mostima(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Mostima>().unwrap();
    let skill = b.actors()[i].skill_definition().unwrap().id.as_str();
    let second = skill == "skchr_mostma_2";
    let third = skill == "skchr_mostma_3";
    b.every_owned_effect(i, AURA_PERIOD, false, move |b| {
        sp_aura(b, i, c);
        true
    });
    b.every_owned_effect(i, AURA_PERIOD, false, move |b| {
        slow_aura(b, i, c);
        true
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
