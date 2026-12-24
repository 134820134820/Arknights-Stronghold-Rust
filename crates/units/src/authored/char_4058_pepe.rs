use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, RadiusOrder, SkillActivation};
use simcore_engine::engine::{SpGainOptions, SpSource};

const S1: &str = "skchr_pepe_1";
const S2: &str = "skchr_pepe_2";
const S3: &str = "skchr_pepe_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug)]
struct Pepe {
    skill: &'static str,
    kill_sp: f64,
    kill_cap: f64,
    lotus: f64,
    rage: f64,
    rage_cap: usize,
    tremor: f64,
    tremor_cap: usize,
    radius: f64,
    reach: f64,
    stun: f64,
    main_stun: f64,
    boost: f64,
    boost_count: usize,
}

#[derive(Debug, Default)]
struct State {
    kills: u32,
    rage: usize,
    tremor: usize,
    boosted: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let selected = match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Instant;
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
            S1
        }
        S2 => {
            skill.range = grid(&d["skill"]["rangeGrid"]);
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
            skill.attack.enabled = true;
            S2
        }
        _ => {
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
            let bat = n(bb, "base_attack_time", 0.);
            let bat_pct = if bat < 0. { bat / unit.stats.bat } else { bat };
            bat_layered(&d["skill"], &mut skill.mods, bat_pct.max(-0.9));
            skill.attack.enabled = true;
            skill.attack.splash_radius = Some(unit.profile.splash_radius);
            S3
        }
    };
    let stun = n(bb, "attack@stun", 0.);
    unit.kit_config = Some(std::sync::Arc::new(Pepe {
        skill: selected,
        kill_sp: n(t0, "sp", 0.),
        kill_cap: n(t0, "max_sp", f64::INFINITY),
        lotus: n(t1, "atk", 0.),
        rage: n(bb, "attack_speed_extra", 0.),
        rage_cap: n(bb, "max_stack_cnt", 2.) as usize,
        tremor: n(bb, "attack@atk", 0.),
        tremor_cap: n(bb, "attack@max_stack_cnt", 0.) as usize,
        radius: unit.profile.splash_radius,
        reach: n(bb, "attack@ability_range_forward_extend", 0.),
        stun,
        main_stun: n(bb, "attack@stun_main", stun),
        boost: n(tb, "atk_scale_e", 1.),
        boost_count: n(tb, "cnt", f64::INFINITY) as usize,
    }));
    unit.install_owned_hooks = Some(install_pepe);
    Ok(())
}

fn install_pepe(battle: &mut Battle, i: usize) {
    let selected = battle.actors()[i].unit_config::<Pepe>().unwrap().skill;
    let hooks = battle.hooks_mut();
    hooks
        .on_damage_taken
        .on_owned(i, 0, false, |battle, target, event, _| {
            if battle.hook_owner() != event.source {
                return;
            }
            let Some(i) = event.source else {
                return;
            };
            let actor = &battle.actors()[i];
            let Some(cfg) = actor.unit_config::<Pepe>() else {
                return;
            };
            if actor.active && cfg.skill == S3 && cfg.stun > 0. && event.tags.contains(&"splash") {
                battle.status(i, target, Status::Stun, cfg.stun);
            }
        });
    hooks
        .on_kill_victim
        .on_owned(i, 0, false, |battle, killer, victim| {
            if battle.hook_owner() != killer {
                return;
            }
            let Some(i) = killer else {
                return;
            };
            if battle.actors()[victim].is_enemy() {
                let actor = &mut battle.actors_mut()[i];
                if actor.active && actor.unit_config::<Pepe>().is_some() {
                    actor.content_mut().get_or_default::<State>().kills += 1;
                }
            }
        });
    let lotus = battle.actors()[i].unit_config::<Pepe>().unwrap().lotus;
    if lotus != 0. {
        battle.hold_aura_on(i, Watch::ANYONE, move |battle| {
            let all = 0..battle.actors().len();
            battle.lease_strongest(
                all,
                "pepe:lotus",
                i,
                lotus,
                |b, j| {
                    let (source, a) = (&b.actors()[i], &b.actors()[j]);
                    a.profession() == Some("WARRIOR")
                        && !a.is_summon()
                        && a.is_alive()
                        && !a.is_hidden()
                        && source.is_alive()
                        && !source.is_hidden()
                },
                |_, _| json!({"atkPct": lotus}),
            );
        });
    }
    let hooks = battle.hooks_mut();
    hooks
        .on_before_attack
        .on_owned(i, 0, false, |battle, i, targets, _, profile| {
            if battle.hook_owner() != Some(i) {
                return;
            }
            let actor = &battle.actors()[i];
            let Some(cfg) = actor.unit_config::<Pepe>() else {
                return;
            };
            let (skill, boost, count) = (cfg.skill, cfg.boost, cfg.boost_count);
            if actor.active && skill == S3 {
                let stacks = actor
                    .content()
                    .get::<State>()
                    .map_or(0, |state| state.tremor);
                profile.splash_radius = cfg.radius + cfg.reach * stacks as f64;
            }
            // The elite module evaluates the normal locks first, before S2's random target override.
            let boosted = boost > 1.
                && targets.first().is_some_and(|&target| {
                    battle
                        .ordered_overlapping_foes(
                            battle.actors()[target].position(),
                            profile.splash_radius,
                            &[],
                            RadiusOrder::Body,
                        )
                        .len()
                        >= count
                });
            battle.actors_mut()[i]
                .content_mut()
                .get_or_default::<State>()
                .boosted = boosted;
        });
    hooks
        .on_damage_hit
        .on_owned(i, 0, false, |battle, _, event| {
            if battle.hook_owner() != event.source {
                return;
            }
            if let Some(actor) = event.source.map(|i| &battle.actors()[i]) {
                if let Some(cfg) = actor.unit_config::<Pepe>() {
                    if event.is_attack
                        && actor
                            .content()
                            .get::<State>()
                            .is_some_and(|state| state.boosted)
                    {
                        // When enough enemies are in the attack, apply
                        // the module's attack bonus before defence.
                        event.amount *= cfg.boost;
                    }
                }
            }
        });
    hooks
        .on_attack
        .on_owned(i, -100, false, |battle, i, _, _, _| {
            if battle.hook_owner() != Some(i) {
                return;
            }
            if let Some(state) = battle.actors_mut()[i].content_mut().get_mut::<State>() {
                state.boosted = false;
            }
        });
    if selected == S1 {
        hooks.on_tick.on_owned(i, 0, false, |battle, _| {
            let i = battle.hook_owner().unwrap();
            let actor = &battle.actors()[i];
            if !actor.is_alive() || actor.is_hidden() {
                return;
            }
            battle.activate_ready_skill(
                i,
                SkillActivation::Prepare(|actor| {
                    let keys: Vec<_> = actor
                        .buffs()
                        .iter()
                        .filter(|buff| Status::abnormal_buff_key(&buff.key))
                        .map(|buff| buff.key.clone())
                        .collect();
                    for key in &keys {
                        actor.remove(key);
                    }
                    !keys.is_empty()
                }),
            );
        });
    }
    if selected == S2 {
        hooks
            // Choose fresh targets for each strike in every attack mode.
            .on_select_attack_targets
            .on_owned(i, 0, false, |battle, i, targets| {
                if battle.hook_owner() != Some(i) {
                    return;
                }
                if battle.actors()[i].active {
                    let targets_in_range = battle.attack_range_candidates(i);
                    if !targets_in_range.is_empty() {
                        let index =
                            (battle.rng_draw() * targets_in_range.len() as f64).floor() as usize;
                        *targets = vec![targets_in_range[index]];
                    }
                }
            });
    }
    hooks.on_skill_open.on_owned(i, 0, false, |battle, i, _| {
        if battle.hook_owner() != Some(i) {
            return;
        }
        let actor = &mut battle.actors_mut()[i];
        let Some(cfg) = actor.unit_config::<Pepe>() else {
            return;
        };
        let (skill, rage, cap) = (cfg.skill, cfg.rage, cfg.rage_cap);
        let state = actor.content_mut().get_or_default::<State>();
        state.kills = 0;
        state.tremor = 0;
        if skill == S2 {
            let stacks = state.rage;
            state.rage = (stacks + 1).min(cap);
            if stacks > 0 {
                actor.put(Buff::new(
                    "pepe:rage",
                    json!({"aspd": rage * stacks as f64}),
                ));
            }
        }
    });
    hooks
        .on_attack_hit
        .on_owned(i, 0, false, |battle, i, target, impact| {
            if battle.hook_owner() != Some(i) {
                return;
            }
            let actor = &battle.actors()[i];
            let Some(cfg) = actor.unit_config::<Pepe>() else {
                return;
            };
            if impact.is_skill()
                && cfg.skill == S3
                && cfg.main_stun > 0.
                && battle.actors()[target].is_alive()
            {
                battle.status(i, target, Status::Stun, cfg.main_stun);
            }
        });
    hooks
        .on_skill_attack_performed
        .on_owned(i, 0, false, |battle, i, _| {
            if battle.hook_owner() != Some(i) {
                return;
            }
            let actor = &mut battle.actors_mut()[i];
            let Some(cfg) = actor.unit_config::<Pepe>().filter(|cfg| cfg.skill == S3) else {
                return;
            };
            let (attack, cap) = (cfg.tremor, cfg.tremor_cap);
            let state = actor.content_mut().get_or_default::<State>();
            if state.tremor < cap {
                state.tremor += 1;
                let amount = attack * state.tremor as f64;
                actor.put(Buff::new("pepe:tremor", json!({"atkPct": amount})));
            }
        });
    hooks.on_skill_end.on_owned(i, 0, false, |battle, i, _| {
        if battle.hook_owner() != Some(i) {
            return;
        }
        let actor = &mut battle.actors_mut()[i];
        let Some(cfg) = actor.unit_config::<Pepe>().filter(|cfg| cfg.skill != S1) else {
            return;
        };
        let (sp, cap) = (cfg.kill_sp, cfg.kill_cap);
        let kills = std::mem::take(&mut actor.content_mut().get_or_default::<State>().kills);
        actor.remove("pepe:rage");
        actor.remove("pepe:tremor");
        if actor.is_alive() && kills > 0 {
            battle.gain_skill_points(
                i,
                (f64::from(kills) * sp).min(cap),
                SpSource::Talent,
                SpGainOptions::default(),
            );
        }
    });
}
