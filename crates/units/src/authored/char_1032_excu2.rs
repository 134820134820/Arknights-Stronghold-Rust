// server/sim/content/kits/ops/chess_char_5_01-excu2.js — chess_char_5_01_a.
use super::{tier5::*, *};
use crate::professions::ReaperHealScale;
use simcore_engine::engine::{AttackPath, Battle, Buff, DamageEvent, Flag, InjuryDodge};
use std::{cell::Cell, rc::Rc};

const S1: &str = "skchr_excu2_1";
const S2: &str = "skchr_excu2_2";
const S3: &str = "skchr_excu2_3";
const DODGE: &str = "excu2:meleeDodge";
const VERDICT: &str = "excu2:verdict";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

/// skchr_excu2_3 blackboard.
#[derive(Clone, Copy, Debug)]
struct Verdict {
    atk: f64,
    max_stacks: usize,
    final_scale: f64,
    heal_ratio: f64,
}

#[derive(Clone, Copy, Debug)]
struct Executor {
    double_attack: f64,
    per_round: f64,
    laterano_ammo: usize,
    laterano_cap: usize,
    dodge: f64,
    refill: usize,
    verdict: Option<Verdict>,
}

#[derive(Debug, Default)]
struct State {
    spent: usize,
    extra_attack: bool,
    attempting_dodge: Cell<bool>,
    /// S3 `unit.mem.verdict`: enemies hit during the skill, in first-hit order.
    verdict: Option<Vec<usize>>,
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
    let mut mods = vec![("atkPct", n(bb, "atk", 0.))];
    match skill.id.as_str() {
        S1 => {
            mods.push(("defIgnoreFlat", n(bb, "def_penetrate_fixed", 0.)));
            skill.range = grid(&raw["rangeGrid"]);
        }
        S3 => {
            let bat = bat_pct(n(bb, "base_attack_time", 0.), unit.stats.bat);
            mods.push(("batPct", bat));
            skill.range = grid(&raw["rangeGrid"]);
            // The spec's `attack` (onEachHit) is an attack override for the whole skill.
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
        // REA-Y's DISPLAY trait value is ASPD; the reaper heal keeps the base value.
        unit.profile.trait_behavior = Some(TraitBehavior::Reaper {
            heal: 50.,
            ignore_buff_damage: false,
        });
    }
    unit.install_owned_hooks = Some(install_talents);
    unit.kit_config = Some(Rc::new(Executor {
        double_attack: n(first, "prob", 0.),
        per_round: n(first, "prob_add", 0.),
        laterano_ammo: n(second, "add_count", 1.).max(0.) as usize,
        laterano_cap: n(second, "add_count_max_stack", 4.).max(0.) as usize,
        dodge: n(bb, "prob", 0.),
        refill: n(bb, "recover_cnt", 1.).max(0.) as usize,
        verdict: (skill.id == S3).then(|| Verdict {
            atk: n(bb, "attack@atk", 0.),
            max_stacks: n(bb, "attack@max_stack_cnt", 30.).max(1.) as usize,
            final_scale: n(bb, "attack@final_atk_scale", 0.),
            heal_ratio: n(bb, "trait_ratio", 1.),
        }),
    }));
    Ok(())
}

fn state(b: &mut Battle, i: usize) -> &mut State {
    b.actor_mut(i).content_mut().get_or_default::<State>()
}

fn starts_dodge(b: &Battle, i: usize, hit: &DamageEvent) -> bool {
    let eligible = hit.path != Some(AttackPath::Ranged)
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

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, skill| {
        let Some(cfg) = b.actors()[i].unit_config::<Executor>().copied() else {
            return;
        };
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
        // skchr_excu2_3.onStart: the reaper trait reads profile.selfHeal on every output.
        if let Some(v) = cfg.verdict {
            state(b, i).verdict = Some(Vec::new());
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<ReaperHealScale>()
                .0 = Some(v.heal_ratio);
        }
    });
    // skchr_excu2_3.attack.onEachHit: main and splash victims of an attack under the skill override.
    h.on_main_attack_hit.on(0, false, |b, i, j, impact| {
        verdict_hit(b, i, j, impact.is_skill())
    });
    h.on_splash_attack_hit.on(0, false, |b, i, j, impact| {
        verdict_hit(b, i, j, impact.is_skill())
    });
    h.on_dodge.on(0, false, |b, i, _, _| {
        let Some(cfg) = b.actors()[i].unit_config::<Executor>() else {
            return;
        };
        let refill = cfg.refill;
        // Dodge success refills ammo even if this damage rejects cancellation.
        if state(b, i).attempting_dodge.replace(false) {
            b.actor_mut(i).add_ammo(refill);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let Some(cfg) = b.actors()[i].unit_config::<Executor>().copied() else {
            return;
        };
        if let Some(v) = cfg.verdict {
            verdict_end(b, i, v);
        }
        b.actor_mut(i).remove(DODGE);
    });
}

fn verdict_hit(b: &mut Battle, i: usize, j: usize, is_skill: bool) {
    if is_skill
        && b.actors()[j].is_enemy()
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

// skchr_excu2_3.onEnd: runs while the skill mods and the verdict stacks still apply.
fn verdict_end(b: &mut Battle, i: usize, v: Verdict) {
    let hit = state(b, i).verdict.take();
    // selfHeal is restored before the final damage, whose reaper heals use the trait value.
    b.actor_mut(i)
        .content_mut()
        .get_or_default::<ReaperHealScale>()
        .0 = None;
    if let Some(hit) = hit
        && b.actors()[i].alive
    {
        for j in hit {
            if b.actors()[j].alive {
                let amount = b.actors()[i].attack() * v.final_scale;
                let mut damage = DamageEvent::new(Some(i), DamageType::Phys, amount);
                damage.is_skill = true;
                damage.tags = vec!["skill", "verdict"];
                b.deal_damage(j, damage);
            }
        }
    }
    b.actor_mut(i).remove(VERDICT);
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
            if b.hook_owner() != Some(i) {
                return;
            }
            let actor = &b.actors()[i];
            let Some(cfg) = actor.unit_config::<Executor>().copied() else {
                return;
            };
            if !actor.alive || actor.is_hidden() {
                return;
            }
            let active = actor.active;
            let deployment = actor.deployment();
            let memory = state(b, i);
            if memory.extra_attack {
                return;
            }
            let prob = cfg.double_attack
                + if active {
                    cfg.per_round * memory.spent as f64
                } else {
                    0.
                };
            if prob <= 0. || b.rng_draw() >= prob.min(1.) {
                return;
            }
            b.after_effect(0., false, move |b| {
                let a = &b.actors()[i];
                if !a.alive
                    || a.is_hidden()
                    || a.deployment() != deployment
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
        });
    // chess_char_5_01_a.install runs after the talents: S3 +attack@atk ATK per bullet spent.
    if b.actors()[unit]
        .unit_config::<Executor>()
        .is_some_and(|c| c.verdict.is_some())
    {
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
