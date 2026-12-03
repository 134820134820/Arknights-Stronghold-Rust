use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Buff};
use std::{collections::HashSet, rc::Rc};

pub(super) const SKILLS: &[&str] = &["skchr_kichi_1", "skchr_kichi_2"];

#[derive(Debug)]
struct Kichi {
    front: Range,
    front_scale: f64,
    luck_scale: f64,
    luck_cap: usize,
    skill: Skill,
}

#[derive(Debug, Clone, Copy)]
enum Skill {
    Stacks { attack: f64, cap: usize },
    Cycle([f64; 3]),
}

#[derive(Debug, Default)]
struct State {
    attacks: usize,
    seen: HashSet<String>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key| n(bb, key, 0.);
    skill.kind = SkillKind::Duration;
    let chosen = if skill.id == SKILLS[0] {
        Skill::Stacks {
            attack: val("atk"),
            cap: n(bb, "max_stack_cnt", 1.).max(1.) as usize,
        }
    } else {
        push_mod(&mut skill.mods, "atkPct", val("atk"));
        Skill::Cycle([
            val("attack@sluggish"),
            val("attack@unmoveable"),
            val("attack@stun"),
        ])
    };
    bat_layered(
        &d["skill"],
        &mut skill.mods,
        bat_mod(
            val("base_attack_time"),
            unit.stats.bat,
            yes(&d["skillText"], "intervalShorter"),
        ),
    );
    unit.install_owned_hooks = Some(install_luck);
    unit.kit_config = Some(Rc::new(Kichi {
        front: grid(&d["traitRange"]).ok_or("Kichi trait range missing")?,
        front_scale: n(&d["traitBb"], "atk_scale", 1.5),
        luck_scale: n(t, "damage_scale", 0.),
        luck_cap: n(t, "max_stack_cnt", 0.).max(0.) as usize,
        skill: chosen,
    }));
    Ok(())
}

fn apply_luck(actor: &mut Actor, scale: f64, count: usize) {
    let mut buff = Buff::new(
        "kichi:luck",
        json!({"dmgDealtMul":1. + scale * count as f64}),
    );
    buff.persist = true;
    actor.put(buff);
}

fn install_luck(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Kichi>().unwrap();
    if c.luck_cap == 0 || c.luck_scale <= 0. {
        return;
    }
    let hooks = b.hooks_mut();
    hooks.on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let actor = b.actor_mut(i);
        let scale = actor.unit_config::<Kichi>().unwrap().luck_scale;
        if let Some(state) = actor.content().get::<State>()
            && !state.seen.is_empty()
        {
            let count = state.seen.len();
            apply_luck(actor, scale, count);
        }
    });
    hooks
        .on_kill_victim
        .on_owned(i, 0, false, |b, killer, victim| {
            let i = b.hook_owner().unwrap();
            if killer != Some(i) || !b.actors()[victim].is_enemy() {
                return;
            }
            let cfg = b.actors()[i].unit_config::<Kichi>().unwrap();
            let (cap, scale) = (cfg.luck_cap, cfg.luck_scale);
            let key = b.actors()[victim].key().to_owned();
            let actor = b.actor_mut(i);
            let seen = &mut actor.content_mut().get_or_default::<State>().seen;
            if seen.len() < cap && seen.insert(key) {
                let count = seen.len();
                apply_luck(actor, scale, count);
            }
        });
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_damage_hit.on(0, false, |battle, target, hit| {
        let Some(i) = hit.source.filter(|_| hit.is_attack) else {
            return;
        };
        if let Some(cfg) = battle.actors()[i].unit_config::<Kichi>() {
            if battle.inside_range(i, target, &cfg.front) {
                hit.amount *= cfg.front_scale;
            }
        }
    });
    hooks.on_skill_open.on(0, false, |battle, i, _| {
        if battle.actors()[i].unit_config::<Kichi>().is_some() {
            let actor = battle.actor_mut(i);
            actor.content_mut().get_or_default::<State>().attacks = 0;
            actor.remove("kichi:s1atk");
        }
    });
    hooks.on_before_skill_cleanup.on(0, false, |battle, i| {
        if battle.actors()[i].unit_config::<Kichi>().is_some() {
            battle.actor_mut(i).remove("kichi:s1atk");
        }
    });
    hooks
        .on_skill_attack_performed
        .on(0, false, |battle, i, targets| {
            let Some(skill) = battle.actors()[i]
                .unit_config::<Kichi>()
                .map(|cfg| cfg.skill)
            else {
                return;
            };
            // S2's debuff (kichi_skchr_02[debuff]) goes with the hit, by the flag the last attack's end left; the flag and
            // S1's stack move on at the attack's end (on_attack_end below)
            let Skill::Cycle(durations) = skill else {
                return;
            };
            let attacks = battle
                .actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .attacks;
            let index = attacks % durations.len();
            let kind = [Status::Sluggish, Status::Bind, Status::Stun][index];
            for &j in targets {
                let t = &battle.actors()[j];
                if t.is_alive() && t.is_enemy() {
                    battle.status(i, j, kind, durations[index]);
                }
            }
        });
    // kichi_skchr_01[listener] / kichi_skchr_02[listener] ON_AFTER_ATTACK: when an attack under the skill ends (the
    // cast's finish callback, ops 2c 2a; an interrupted attack ends too): S1 adds its ATK stack, S2 moves its flag on.
    hooks.on_attack_end.on(0, false, |battle, i| {
        let Some(skill) = battle.actors()[i]
            .unit_config::<Kichi>()
            .map(|cfg| cfg.skill)
            .filter(|_| battle.actors()[i].active)
        else {
            return;
        };
        let actor = battle.actor_mut(i);
        let state = actor.content_mut().get_or_default::<State>();
        let index = state.attacks;
        state.attacks += 1;
        if let Skill::Stacks { attack, cap } = skill {
            let gain = attack * (index + 1).min(cap) as f64;
            actor.put(Buff::new("kichi:s1atk", json!({"atkPct":gain})));
        }
    });
}
