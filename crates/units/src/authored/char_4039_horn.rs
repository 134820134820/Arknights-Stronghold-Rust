// 号角.
use super::*;
use serde_json::json;
use simcore_engine::engine::{AttackType, Battle, Buff, DT, DamageEvent, HealOptions, UnitImpact};
use std::rc::Rc;

const S1: &str = "skchr_horn_1";
const S2: &str = "skchr_horn_2";
const S3: &str = "skchr_horn_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const OVERLOAD: &str = "horn:overload";
// Seconds between aura refreshes, and the lifetime of each refreshed buff.
const AURA_INTERVAL: f64 = 0.25;
const AURA_DURATION: f64 = 0.5;
// Each application of S1 reveals
// the target for one second.
const FLARE_REVEAL: f64 = 1.0;
// S2 overloads once half of its ammo is used. Then the module's refresh interval and buff lifetime.
const AMMO_OVERLOAD: f64 = 0.5;
const MODULE_INTERVAL: f64 = 0.2;
const MODULE_DURATION: f64 = 0.3;

#[derive(Clone, Copy, Debug)]
struct Horn {
    selected: &'static str,
    defense_aura: f64,
    blood_hp: f64,
    blood_heal: f64,
    blood_speed: f64,
    blood_def: f64,
    blocked_scale: f64,
    module_speed: f64,
    initial_speed: f64,
    initial_def: f64,
    flare_radius: f64,
    flare_duration: f64,
    ammo: usize,
    ammo_arts: f64,
    overload_start: f64,
    overload_atk: f64,
    overload_interval: f64,
    overload_peak: f64,
    overload_ramp: f64,
}

#[derive(Debug, Default)]
struct State {
    blood: bool,
    elapsed: f64,
    accumulated: f64,
    overload: bool,
    flares: Vec<Flare>,
}

#[derive(Clone, Copy, Debug)]
struct Flare {
    position: (f64, f64),
    until: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let total = skill.duration.max(0.1);
    let ramp = n(bb, "horn_s_3[overload_start].damage_duration", total / 2.)
        .min(total)
        .max(0.1);
    let ammo = n(bb, "attack@s2.trigger_time", 10.).max(1.) as usize;
    let selected = match skill.id.as_str() {
        S1 => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
            S1
        }
        S2 => {
            skill.kind = SkillKind::Ammo;
            skill.ammo = ammo;
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "attack@s2.atk_scale", 1.));
            skill.attack.fortress_melee_splash = true;
            S2
        }
        _ => {
            skill.duration = total;
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(
                &mut skill.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false),
            );
            S3
        }
    };
    unit.kit_config = Some(Rc::new(Horn {
        selected,
        defense_aura: n(t0, "atk", 0.),
        blood_hp: n(t1, "max_hp", 0.),
        blood_heal: n(t1, "hp_ratio", 1.),
        blood_speed: n(t1, "attack_speed", 0.),
        blood_def: n(t1, "def", 0.),
        blocked_scale: n(&d["traitBb"], "atk_scale", 1.),
        initial_speed: n(&d["moduleTalents"], "horn_e_003_t[attr].attack_speed", 0.),
        initial_def: n(&d["moduleTalents"], "horn_e_003_t[attr].def", 0.),
        module_speed: n(&d["moduleTalents"], "attack_speed", 0.),
        flare_radius: n(bb, "projectile_range", 1.7),
        flare_duration: n(bb, "projectile_delay_time", 6.),
        ammo,
        ammo_arts: n(bb, "attack@s2.magic_atk_scale", 0.),
        overload_start: total - ramp,
        overload_atk: n(bb, "horn_s_3[overload_start].atk", n(bb, "atk", 0.)) - n(bb, "atk", 0.),
        overload_interval: n(bb, "horn_s_3[overload_start].interval", 0.2).max(0.05),
        overload_peak: n(bb, "horn_s_3[overload_start].hp_ratio", 0.),
        overload_ramp: ramp,
    }));
    unit.install_owned_hooks = Some(install_owned);
    Ok(())
}

fn reveal(b: &mut Battle, i: usize, radius: f64) {
    let now = b.time();
    let state = b.actor_mut(i).content_mut().get_or_default::<State>();
    state.flares.retain(|flare| flare.until > now + 1e-9);
    let flares = state.flares.clone();
    for flare in flares {
        for j in 0..b.actors().len() {
            let a = &b.actors()[j];
            if a.is_enemy()
                && a.is_alive()
                && !a.is_hidden()
                && a.overlaps_circle(flare.position.0, flare.position.1, radius)
            {
                b.status(i, j, Status::Reveal, FLARE_REVEAL);
            }
        }
    }
}

fn burn(b: &mut Battle, i: usize, c: Horn) {
    let a = b.actor_mut(i);
    let state = a.content_mut().get_or_default::<State>();
    state.elapsed += DT;
    if !state.overload && state.elapsed >= c.overload_start - 1e-9 {
        state.overload = true;
        let mods = if c.overload_atk == 0. {
            Value::Null
        } else {
            json!({"atkPct":c.overload_atk})
        };
        a.put(Buff::new(OVERLOAD, mods));
    }
    if c.overload_peak <= 0. {
        return;
    }
    let state = a.content_mut().get_or_default::<State>();
    if !state.overload {
        return;
    }
    state.accumulated += DT;
    while b.actors()[i].is_alive() {
        let a = b.actor_mut(i);
        let state = a.content_mut().get_or_default::<State>();
        if state.accumulated < c.overload_interval {
            break;
        }
        state.accumulated -= c.overload_interval;
        let rate = c.overload_peak * ((state.elapsed - c.overload_start) / c.overload_ramp).min(1.);
        if rate > 0. {
            b.apply_skipped_loss(
                i,
                b.actors()[i].max_hp() * rate * c.overload_interval,
                Some(i),
                &[],
            );
        }
    }
}

fn arts(b: &mut Battle, i: usize, j: usize, impact: UnitImpact) {
    let target = &b.actors()[j];
    if impact.bonus_arts_scale <= 0. || !target.is_enemy() || !target.is_alive() {
        return;
    }
    let mut hit = DamageEvent::new(
        Some(i),
        DamageType::Arts,
        b.actors()[i].attack() * impact.bonus_arts_scale,
    );
    hit.attack_type = AttackType::Splash;
    hit.off_target = true;
    hit.is_skill = true;
    hit.tags = vec!["skill", "hornOverload"];
    b.deal_damage(j, hit);
}

fn install_owned(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Horn>().unwrap();
    if c.defense_aura != 0. {
        b.every_owned_effect(i, AURA_INTERVAL, false, move |b| {
            if b.actors()[i].is_alive() {
                for j in 0..b.actors().len() {
                    let a = &b.actors()[j];
                    if a.is_alive() && a.is_operator() && a.profession() == Some("TANK") {
                        let mut buff = Buff::new("horn:fortress", json!({"atkPct":c.defense_aura}));
                        buff.left = AURA_DURATION;
                        b.actor_mut(j).put(buff);
                    }
                }
            }
            true
        });
    }
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).content_mut().get_or_default::<State>().blood = false;
            let c = *b.actors()[i].unit_config::<Horn>().unwrap();
            if c.initial_speed != 0. || c.initial_def != 0. {
                b.actor_mut(i).put(Buff::new(
                    "horn:beforeRevival",
                    json!({"aspd": c.initial_speed, "defPct": c.initial_def}),
                ));
            }
        }
    });
    b.hooks_mut()
        .on_fatal
        .on_owned(i, -40, false, |b, i, _, _, prevented| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = b.actor_mut(i);
            let Some(c) = a.unit_config::<Horn>().copied() else {
                return;
            };
            let state = a.content_mut().get_or_default::<State>();
            if *prevented || state.blood {
                return;
            }
            state.blood = true;
            a.remove("horn:beforeRevival");
            *prevented = true;
            // The buff comes first, since its max-HP cut rescales current HP at once; then HP is kept at 1 or more.
            a.put(Buff::new(
                "horn:bloodBattle",
                json!({
                    "hpMul":1. - c.blood_hp, "aspd":c.blood_speed, "defPct":c.blood_def,
                }),
            ));
            a.set_current_hp(a.hp().max(1.));
            b.heal_with_options(
                i,
                i,
                b.actors()[i].max_hp() * c.blood_heal,
                HealOptions::SELF,
            );
        });
    if c.module_speed != 0. {
        b.every_owned_effect(i, MODULE_INTERVAL, false, move |b| {
            let a = b.actor_mut(i);
            if a.is_alive() && a.blocked_enemies().is_empty() {
                let mut buff = Buff::new("horn:moduleY", json!({"aspd":c.module_speed}));
                buff.left = MODULE_DURATION;
                a.put(buff);
            }
            true
        });
    }
    if c.selected != S3 {
        b.hooks_mut()
            .on_before_attack
            .on_owned(i, -100, false, |b, i, _, skill, profile| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let a = &b.actors()[i];
                let Some(c) = a.unit_config::<Horn>() else {
                    return;
                };
                if skill && c.selected == S1 && profile.ranged {
                    profile.splash_radius = profile.splash_radius.max(c.flare_radius);
                }
                if skill && c.selected == S2 {
                    let shot = c.ammo.saturating_sub(a.skill_rounds()) + 1;
                    if shot as f64 > c.ammo as f64 * AMMO_OVERLOAD + 1e-9 {
                        profile.bonus_arts_scale = c.ammo_arts;
                    }
                }
            });
    }
    if c.selected == S1 {
        b.every_owned_effect(i, AURA_INTERVAL, false, move |b| {
            reveal(b, i, c.flare_radius);
            true
        });
    }
    if c.selected == S3 {
        b.hooks_mut()
            .on_skill_open
            .on_owned(i, 0, false, |b, i, skill| {
                if b.hook_owner() == Some(i) && skill.id == S3 {
                    let state = b.actor_mut(i).content_mut().get_or_default::<State>();
                    state.elapsed = 0.;
                    state.accumulated = 0.;
                    state.overload = false;
                }
            });
        b.hooks_mut()
            .on_skill_tick
            .on_owned(i, 0, false, |b, i, skill| {
                if b.hook_owner() == Some(i)
                    && skill.id == S3
                    && let Some(c) = b.actors()[i].unit_config::<Horn>().copied()
                {
                    burn(b, i, c);
                }
            });
        b.hooks_mut()
            .on_before_skill_cleanup
            .on_owned(i, 0, false, |b, i| {
                if b.hook_owner() == Some(i) {
                    b.actor_mut(i).remove(OVERLOAD);
                }
            });
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_damage_hit.on(0, false, |b, j, hit| {
        let Some(i) = hit
            .source
            .filter(|_| hit.is_attack && !hit.off_target)
        else {
            return;
        };
        if let Some(c) = b.actors()[i].unit_config::<Horn>()
            && c.blocked_scale > 1.
            && b.actors()[j].blocker().is_some()
        {
            hit.amount *= c.blocked_scale;
        }
    });
    h.on_main_attack_hit.on(0, false, arts);
    h.on_splash_attack_hit.on(0, false, arts);
    h.on_attack_landed.on(0, false, |b, i, position, impact| {
        let Some(c) = b.actors()[i].unit_config::<Horn>().copied() else {
            return;
        };
        if c.selected == S1 && impact.is_skill() && impact.is_ranged() {
            let until = b.time() + c.flare_duration;
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .flares
                .push(Flare { position, until });
        }
    });
}
