use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::Landing;
use serde_json::json;
use simcore_engine::engine::{AttackType, Attr, Battle, Buff, DamageEvent, HealOptions, UnitImpact};

const S1: &str = "skchr_horn_1";
const S2: &str = "skchr_horn_2";
const S3: &str = "skchr_horn_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const OVERLOAD: &str = "horn:overload";
// S1's flares look for enemies this often.
const FLARE_EVERY: f64 = 0.25;
// Each application of S1 reveals
// the target for one second.
const FLARE_REVEAL: f64 = 1.0;
// S2's overload starts here.
const AMMO_OVERLOAD: f64 = 0.5;

#[derive(Clone, Copy, Debug)]
struct Horn {
    selected: &'static str,
    defense_aura: f64,
    blood_hp: f64,
    blood_heal: f64,
    blood_speed: f64,
    blood_def: f64,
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
    accumulated: Beat,
    overload: bool,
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
            skill.attack.splash_hits_invisible = true;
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
    unit.on_landing = Some(land);
    unit.kit_config = Some(std::sync::Arc::new(Horn {
        selected,
        defense_aura: n(t0, "atk", 0.),
        blood_hp: n(t1, "max_hp", 0.),
        blood_heal: n(t1, "hp_ratio", 1.),
        blood_speed: n(t1, "attack_speed", 0.),
        blood_def: n(t1, "def", 0.),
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

fn burn(b: &mut Battle, i: usize, c: Horn) {
    let dt = b.dt();
    let a = b.actor_mut(i);
    let state = a.content_mut().get_or_default::<State>();
    state.elapsed += dt;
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
    if state.accumulated.at_frame_start(dt, Cadence::delayed(c.overload_interval)) {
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
    let mut hit = DamageEvent::classified(
        Some(i),
        DamageType::Arts,
        b.actors()[i].attack() * impact.bonus_arts_scale,
        DamagePath::Ranged,
        AttackType::Splash,
    );
    hit.off_target = true;
    hit.is_skill = true;
    hit.tags = vec!["skill", "hornOverload"];
    b.deal_damage(j, hit);
}

fn install_owned(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Horn>().unwrap();
    if c.defense_aura != 0. {
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let on = b.actors()[i].is_alive();
            let all = 0..b.actors().len();
            b.lease_strongest(
                all,
                "horn:fortress",
                i,
                c.defense_aura,
                |b, j| {
                    let a = &b.actors()[j];
                    on && a.is_alive() && a.is_operator() && a.profession() == Some("TANK")
                },
                |_, _| json!({"atkPct":c.defense_aura}),
            );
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
        .on_owned(i, fatal_order::TALENT, false, |b, i, _, _, outcome| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = b.actor_mut(i);
            let Some(c) = a.unit_config::<Horn>().copied() else {
                return;
            };
            let state = a.content_mut().get_or_default::<State>();
            if !outcome.is_lethal() || state.blood {
                return;
            }
            state.blood = true;
            a.remove("horn:beforeRevival");
            outcome.hold();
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
        b.block_stats(i, "horn:moduleY", move |holding| (!holding).then_some([(Attr::Aspd, c.module_speed)]));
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
    if c.selected == S3 {
        b.hooks_mut()
            .on_skill_open
            .on_owned(i, 0, false, |b, i, skill| {
                if b.hook_owner() == Some(i) && skill.id == S3 {
                    let state = b.actor_mut(i).content_mut().get_or_default::<State>();
                    state.elapsed = 0.;
                    state.accumulated.reset();
                    state.overload = false;
                }
            });
        b.hooks_mut()
            .on_skill_tick
            .for_unit(i, |b, i, skill| {
                if skill.id == S3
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
    h.on_main_attack_hit.on(0, false, arts);
    h.on_splash_attack_hit.on(0, false, arts);
}

fn land(b: &mut Battle, shot: Landing) {
    let Some(c) = shot.config::<Horn>(b).copied().filter(|c| c.selected == S1) else { return };
    if !shot.is_skill() || !shot.is_ranged() { return; }
    let until = b.time() + c.flare_duration;
    b.schedule_periodic(Cadence::delayed(FLARE_EVERY), None, move |b| {
        if b.time() + 1e-9 >= until { return false; }
        for j in 0..b.actors().len() {
            let a = &b.actors()[j];
            if a.is_enemy() && a.is_alive() && !a.is_hidden()
                && a.overlaps_circle(shot.point.0, shot.point.1, c.flare_radius)
            {
                shot.status(b, j, Status::Reveal, FLARE_REVEAL);
            }
        }
        true
    });
}
