use super::{tier5::*, *};
use crate::professions::ReaperHealScale;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Buff, DamageEvent, Flag, InjuryDodge};
use simcore_model::{clip::playback_scale, wave_content::event_steps_from};
use std::cell::Cell;

const S1: &str = "skchr_excu2_1";
const S2: &str = "skchr_excu2_2";
const S3: &str = "skchr_excu2_3";
const DODGE: &str = "excu2:meleeDodge";
const AMMO_DODGE: &str = "excu2:ammoDodge";
const VERDICT: &str = "excu2:verdict";
/// S3's ATK, with SP recovery and skills stopped, held on through the ending clip.
const CLOSING: &str = "excu2:closing";
/// S3's ending clip: 1 s on its own time, the strike at 0.4 s.
const CLOSING_CLIP: f64 = 1.;
const CLOSING_EVENT: f32 = 0.4;
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

/// skchr_excu2_3 blackboard.
#[derive(Clone, Copy, Debug)]
struct Verdict {
    skill_atk: f64,
    atk: f64,
    max_stacks: usize,
    final_scale: f64,
    heal_ratio: f64,
}

#[derive(Clone, Copy, Debug)]
struct Executor {
    double_attack: f64,
    per_round: f64,
    followup_penetration: f64,
    laterano_ammo: usize,
    laterano_cap: usize,
    dodge: f64,
    ammo_dodge: f64,
    ammo_ratio: f64,
    refill: usize,
    verdict: Option<Verdict>,
}

#[derive(Debug, Default)]
struct State {
    magazine: usize,
    spent: usize,
    extra_attack: bool,
    attempting_dodge: Cell<bool>,
    /// S3: enemies hit during the skill, in first-hit order.
    verdict: Option<Vec<usize>>,
    closing: Option<Closing>,
}

/// The ending attack: waiting to start, then its clip.
#[derive(Debug)]
struct Closing {
    marked: Vec<usize>,
    clip: Option<Clip>,
}

/// Frames played, on which the verdict falls and on which the clip ends.
#[derive(Clone, Copy, Debug)]
struct Clip {
    frame: u32,
    strike: u32,
    end: u32,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let first = &d["namedTalents"][0]["bb"];
    let second = &d["namedTalents"][1]["bb"];
    skill.kind = SkillKind::Ammo;
    skill.duration = 0.;
    let default_ammo = match skill.id.as_str() {
        S1 => 8.,
        S3 => 16.,
        _ => 12.,
    };
    skill.ammo = n(bb, "attack@trigger_time", default_ammo).max(1.) as usize;
    let mut mods = vec![("atkPct", n(bb, "atk", 0.) + n(second, "atk", 0.))];
    match skill.id.as_str() {
        S1 => {
            mods.push(("defIgnoreFlat", n(bb, "def_penetrate_fixed", 0.)));
            skill.range = grid(&raw["rangeGrid"]);
        }
        S3 => {
            let bat = bat_pct(n(bb, "base_attack_time", 0.), unit.stats.bat);
            mods.push(("batPct", bat));
            skill.range = grid(&raw["rangeGrid"]);
            // The skill overrides the attack for its whole duration.
            skill.attack.enabled = true;
        }
        _ => {
            mods.push(("defPct", n(bb, "def", 0.)));
            mods.push(("blockCnt", n(bb, "block_cnt", 0.)));
        }
    }
    skill.mods.extend(
        mods.into_iter()
            .filter(|(_, v)| *v != 0.)
            .map(|(k, v)| (k.to_owned(), v)),
    );
    if !d["moduleTalents"]["trigger_cnt[equip]"].is_null() {
        // This module's trait value is attack speed; the reaper heal keeps the base value.
        unit.profile.trait_behavior = Some(TraitBehavior::Reaper {
            heal: 50.,
            ignore_buff_damage: false,
        });
    }
    unit.install_owned_hooks = Some(install_talents);
    unit.double_attack_chance = Some(double_attack_chance);
    unit.kit_config = Some(std::sync::Arc::new(Executor {
        double_attack: n(first, "prob", 0.),
        followup_penetration: n(first, "def_penetrate_fixed", 0.),
        per_round: n(first, "prob_add", 0.),
        laterano_ammo: n(second, "add_count", 1.).max(0.) as usize,
        laterano_cap: n(second, "add_count_max_stack", 4.).max(0.) as usize,
        dodge: n(bb, "prob", 0.),
        ammo_dodge: n(second, "prob", 0.),
        ammo_ratio: n(second, "ratio", 0.),
        refill: n(bb, "recover_cnt", 1.).max(0.) as usize,
        verdict: (skill.id == S3).then(|| Verdict {
            skill_atk: n(bb, "atk", 0.),
            atk: n(bb, "attack@atk", 0.),
            max_stacks: n(bb, "attack@max_stack_cnt", 30.).max(1.) as usize,
            final_scale: n(bb, "attack@final_atk_scale", 0.),
            heal_ratio: n(bb, "trait_ratio", 1.),
        }),
    }));
    Ok(())
}

/// Keeps every skill of hers from opening between the two strikes of a double attack.
const IN_MULTI_ATTACK: &str = "excu2:multi-attack";

fn double_attack_chance(a: &Actor) -> f64 {
    let (Some(cfg), Some(memory)) = (a.unit_config::<Executor>(), a.content().get::<State>())
    else {
        return a.unit_config::<Executor>().map_or(0., |cfg| cfg.double_attack);
    };
    if memory.extra_attack {
        return 0.;
    }
    cfg.double_attack + if a.active { cfg.per_round * memory.spent as f64 } else { 0. }
}

fn state(b: &mut Battle, i: usize) -> &mut State {
    b.actor_mut(i).content_mut().get_or_default::<State>()
}

fn starts_dodge(b: &Battle, i: usize, hit: &DamageEvent) -> bool {
    let eligible = hit.path == DamagePath::Melee
        && hit
            .source
            .is_some_and(|source| b.actors()[source].is_enemy());
    if eligible && let Some(state) = b.actors()[i].content().get::<State>() {
        state.attempting_dodge.set(true);
    }
    eligible
}

fn after_injury(b: &mut Battle, i: usize, _: &Buff, _: &DamageEvent, _: f64, _: bool) {
    state(b, i).attempting_dodge.set(false);
}

fn ammo_dodge(b: &mut Battle, i: usize, cfg: Executor, on: bool) {
    if !on {
        b.actor_mut(i).remove(AMMO_DODGE);
    } else if b.actors()[i].buff(AMMO_DODGE).is_none() {
        let mut buff = Buff::new(AMMO_DODGE, Value::Null);
        buff.injury.dodge = Some(InjuryDodge {
            matches: |_, _, hit| matches!(hit.kind, DamageType::Phys | DamageType::Arts),
            probability: Some(cfg.ammo_dodge),
            consume_on_success: false,
        });
        b.actor_mut(i).put(buff);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(cfg) = b.actors()[i].unit_config::<Executor>().copied().filter(|c| c.ammo_dodge > 0.) else {
            return;
        };
        recheck_on_deploy(b, i, AMMO_DODGE, 0.2, move |b, i| {
            let a = &b.actors()[i];
            if a.active {
                let max = a.content().get::<State>().map_or(0, |s| s.magazine);
                ammo_dodge(b, i, cfg, a.skill_rounds() as f64 >= max as f64 * cfg.ammo_ratio);
            }
        });
    });
    h.on_damage_calculate.from_kit::<Executor>(0, false, |b, _, hit| {
        if hit.is_attack()
            && let Some(i) = hit.source
            && let Some(cfg) = b.actors()[i].unit_config::<Executor>()
            && b.actors()[i].content().get::<State>().is_some_and(|s| s.extra_attack)
        {
            hit.def_ignore_flat += cfg.followup_penetration;
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        let Some(cfg) = b.actors()[i].unit_config::<Executor>().copied() else {
            return;
        };
        if cfg.ammo_dodge > 0. {
            ammo_dodge(b, i, cfg, true);
        }
        if skill.id == S2 {
            let mut buff = Buff::new(DODGE, Value::Null);
            buff.injury.priority = 2000;
            buff.injury.dodge = Some(InjuryDodge {
                matches: starts_dodge,
                probability: Some(cfg.dodge),
                consume_on_success: false,
            });
            buff.injury.observe = Some(after_injury);
            b.actor_mut(i).put(buff);
        }
        // S3 start: the reaper trait reads this heal ratio on every output.
        if let Some(v) = cfg.verdict {
            close(b, i);
            state(b, i).verdict = Some(Vec::new());
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<ReaperHealScale>()
                .0 = Some(v.heal_ratio);
        }
    });
    h.on_damage_output.from_kit::<Executor>(0, false, |b, j, hit, _| {
        if let Some(i) = hit.source {
            verdict_hit(b, i, j);
        }
    });
    h.on_dodge.on(0, false, |b, i, _| {
        let Some(cfg) = b.actors()[i].unit_config::<Executor>() else {
            return;
        };
        let refill = cfg.refill;
        if state(b, i).attempting_dodge.replace(false) {
            b.actor_mut(i).recover_ammo(refill);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let Some(cfg) = b.actors()[i].unit_config::<Executor>().copied() else {
            return;
        };
        if let Some(v) = cfg.verdict {
            open_closing(b, i, v);
        }
        b.actor_mut(i).remove(AMMO_DODGE);
        b.actor_mut(i).remove(DODGE);
    });
}

fn verdict_hit(b: &mut Battle, i: usize, j: usize) {
    if b.actors()[j].is_enemy()
        && let Some(hit) = b
            .actor_mut(i)
            .content_mut()
            .get_mut::<State>()
            .and_then(|s| s.verdict.as_mut())
        && !hit.contains(&j)
    {
        hit.push(j);
    }
}

// S3's end: one more attack on every marked enemy on the field is the verdict. S3's ATK, its stacks and the
// trait's heal last until that cast is over; the module's ATK and the slower attack end with the skill.
fn open_closing(b: &mut Battle, i: usize, v: Verdict) {
    let marked = state(b, i).verdict.take().unwrap_or_default();
    if !b.actors()[i].alive {
        close(b, i);
        return;
    }
    let mut held = Buff::new(CLOSING, json!({"atkPct": v.skill_atk}));
    held.flags = json!({"noSp":true,"silence":true,"disarm":true});
    b.actor_mut(i).put(held);
    state(b, i).closing = Some(Closing { marked, clip: None });
}

fn close(b: &mut Battle, i: usize) {
    state(b, i).closing = None;
    let a = b.actor_mut(i);
    a.remove(VERDICT);
    a.remove(CLOSING);
    a.content_mut().get_or_default::<ReaperHealScale>().0 = None;
}

fn tick_closing(b: &mut Battle, i: usize) {
    let frame = b.frame();
    let dt = b.dt();
    let a = &b.actors()[i];
    let Some(closing) = a.content().get::<State>().and_then(|s| s.closing.as_ref()) else {
        return;
    };
    let unable = !a.alive
        || a.is_hidden()
        || a.flag(Flag::Stun)
        || a.buffs().iter().any(|x| x.key != CLOSING && x.flags["disarm"] == true);
    let mut clip = match closing.clip {
        // Cut short, the attack brings no verdict; one yet to start waits.
        Some(_) if unable => {
            close(b, i);
            b.switch_attack_mode(i, 0);
            return;
        }
        None if unable => return,
        Some(clip) => clip,
        None => {
            let slow = a.slow_down();
            let scale = playback_scale(CLOSING_CLIP, Some(CLOSING_CLIP), None, a.interval(), slow);
            Clip {
                frame: 0,
                strike: event_steps_from(frame, CLOSING_EVENT, 0., 1. / scale as f32),
                end: (CLOSING_CLIP * scale / dt).round() as u32,
            }
        }
    };
    if clip.frame == clip.strike {
        let marked = closing.marked.clone();
        verdict(b, i, marked);
    }
    if clip.frame >= clip.end {
        close(b, i);
        b.switch_attack_mode(i, 0);
        return;
    }
    clip.frame += 1;
    if let Some(closing) = state(b, i).closing.as_mut() {
        closing.clip = Some(clip);
    }
}

fn verdict(b: &mut Battle, i: usize, marked: Vec<usize>) {
    let Some(v) = b.actors()[i].unit_config::<Executor>().and_then(|c| c.verdict) else {
        return;
    };
    for j in marked {
        if b.actors()[j].alive {
            let amount = b.actors()[i].attack() * v.final_scale;
            let mut damage = DamageEvent::classified(
                Some(i), DamageType::Phys, amount,
                DamagePath::Melee,
                AttackType::Normal,
            );
            damage.is_skill = true;
            damage.tags = vec!["skill", "verdict"];
            b.deal_damage(j, damage);
        }
    }
}

/// Frames between the two strikes of the double attack that replaces an attack, at the attack's playback speed.
fn followup_gap(a: &Actor) -> u32 {
    let skill = a.skill_definition().filter(|_| a.active).map(|k| k.id.as_str());
    let (clip, first, second, cap) = match skill {
        Some(S2) => (1.3, 0.4, 16. / 30., 1.),
        Some(S3) => (49. / 30., 8. / 30., 11. / 30., 1.2),
        _ => (1.3, 0.3, 11. / 30., 1.),
    };
    let speed = 1. / playback_scale(clip, None, Some(cap), a.interval(), a.slow_down()) as f32;
    let frame = a.frame();
    event_steps_from(frame, second, 0., speed) - event_steps_from(frame, first, 0., speed)
}

fn install_talents(b: &mut Battle, unit: usize) {
    b.hooks_mut()
        .on_skill_start
        .on_owned(unit, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                state(b, i).spent = 0;
            }
        });
    b.hooks_mut()
        .on_skill_end
        .on_owned(unit, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                state(b, i).spent = 0;
            }
        });
    b.hooks_mut()
        .on_ammo_used
        .on_owned(unit, 0, false, |b, i, _, _| {
            if b.hook_owner() == Some(i) {
                state(b, i).spent += 1;
            }
        });
    b.hooks_mut()
        .on_attack
        .on_owned(unit, 0, false, |b, i, _, _, _| {
            let dt = b.dt();
            if b.hook_owner() != Some(i) {
                return;
            }
            let actor = &b.actors()[i];
            if !actor.alive || actor.is_hidden() {
                return;
            }
            let deployment = actor.deployment();
            if state(b, i).extra_attack {
                return;
            }
            if !b.actors()[i].double_attack {
                return;
            }
            b.actor_mut(i).put(Buff::new(IN_MULTI_ATTACK, Value::Null));
            let gap = followup_gap(&b.actors()[i]);
            let attack = b.actors()[i].attack_count();
            b.after_effect(f64::from(gap) * dt, false, move |b| {
                let a = &b.actors()[i];
                if !a.alive
                    || a.is_hidden()
                    || a.deployment() != deployment
                    || a.attack_count() != attack
                    || a.in_skill_state()
                    || a.flag(Flag::Stun)
                    || a.flag(Flag::Disarm)
                {
                    return;
                }
                state(b, i).extra_attack = true;
                b.force_attack(i, None, true);
                state(b, i).extra_attack = false;
            });
        });
    b.hooks_mut().on_attack_end.on_owned(unit, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).remove(IN_MULTI_ATTACK);
        }
    });
    b.hooks_mut()
        .on_skill_start
        .on_owned(unit, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(cfg) = b.actors()[i].unit_config::<Executor>().copied() else {
                return;
            };
            let allies = b
                .actors()
                .iter()
                .filter(|a| {
                    a.alive
                        && !a.is_hidden()
                        && a.is_operator()
                        && (a.nation() == Some("laterano")
                            || a.natural_bonds().iter().any(|bond| bond == "lateranoShip"))
                })
                .count();
            b.actor_mut(i)
                .add_ammo(allies.min(cfg.laterano_cap) * cfg.laterano_ammo);
            state(b, i).magazine = b.actors()[i].skill_rounds();
        });
    // S3: each bullet spent adds `attack@atk` ATK. Installed after the talents.
    if b.actors()[unit]
        .unit_config::<Executor>()
        .is_some_and(|c| c.verdict.is_some())
    {
        b.hooks_mut().on_tick.on_owned(unit, 0, false, |b, _| {
            if let Some(i) = b.hook_owner() {
                tick_closing(b, i);
            }
        });
        b.hooks_mut()
            .on_ammo_used
            .on_owned(unit, 0, false, |b, i, _, _| {
                if b.hook_owner() != Some(i) || !b.actors()[i].active {
                    return;
                }
                let Some(v) = b.actors()[i]
                    .unit_config::<Executor>()
                    .and_then(|c| c.verdict)
                else {
                    return;
                };
                // The buff already held gains a stack in place.
                let mut buff = b.actors()[i]
                    .buffs()
                    .iter()
                    .find(|x| x.key == VERDICT)
                    .cloned()
                    .unwrap_or_else(|| {
                        let mut x = Buff::new(VERDICT, mods(&[("atkPct", v.atk)]));
                        x.stacks = 0;
                        x
                    });
                buff.stacks = (buff.stacks + 1).min(v.max_stacks);
                buff.left = f64::INFINITY;
                b.actor_mut(i).put(buff);
            });
    }
}
