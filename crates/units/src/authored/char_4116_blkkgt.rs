use simcore_engine::engine::{Beat, Cadence};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Pull, hooks::Hooks};
use std::collections::HashSet;

const S1: &str = "skchr_blkkgt_1";
const S2: &str = "skchr_blkkgt_2";
const S3: &str = "skchr_blkkgt_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug)]
struct Legend {
    probability: f64,
    skill_probability: f64,
    critical: f64,
    tremble: f64,
    penetration: f64,
    entry_tremble: f64,
    cuts: Cuts,
}

#[derive(Debug)]
enum Cuts {
    Attack,
    Burst {
        grid: Range,
        limit: usize,
        scale: f64,
        free: usize,
        blocked: usize,
    },
    Draw {
        limit: usize,
        count: usize,
        interval: f64,
        scale: f64,
        pull_interval: f64,
        pull: f64,
        final_scale: f64,
        final_pull: f64,
    },
}

#[derive(Debug, Default)]
struct Memory {
    // The entry talent observes an enemy only once across all deployments.
    seen: HashSet<usize>,
    slashes: usize,
    slash_elapsed: Beat,
    pulls: usize,
    pull_elapsed: Beat,
    finale: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let val = |key, default| n(bb, key, default);
    let range = grid(&raw["rangeGrid"]).filter(|g| !g.is_empty());
    let cuts = match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Instant;
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(val("atk_scale_s1", 1.0));
            skill.max_targets = Some(val("max_target", 5.0).max(1.0) as usize);
            skill.range = range;
            Cuts::Attack
        }
        S2 => {
            skill.kind = instant_kind(skill.charges);
            Cuts::Burst {
                grid: range.unwrap_or_else(|| vec![[0, 0], [0, 1]]),
                limit: val("max_target", 5.0).max(1.0) as usize,
                scale: val("dot_scale", 1.0),
                free: val("blkkgt_s_2[not_blocked].trig_cnt", 2.0) as usize,
                blocked: val("blkkgt_s_2[blocked].trig_cnt", 3.0) as usize,
            }
        }
        S3 => {
            let interval = val("d_hit_interval", 0.3).max(0.05);
            let count = raw["description"]
                .as_str()
                .and_then(|s| s.split_once("总计"))
                .and_then(|(_, s)| s.split_once('次'))
                .and_then(|(s, _)| s.parse::<usize>().ok())
                .unwrap_or(10)
                .max(1);
            skill.duration = count as f64 * interval;
            skill.range = range;
            skill.attack.enabled = true;
            skill.attack.no_attack = true;
            Cuts::Draw {
                limit: val("max_target", 1.0).max(1.0) as usize,
                count,
                interval,
                scale: val("d_atk_scale", 1.0),
                pull_interval: val("p_hit_interval", 1.0).max(0.1),
                pull: val("p_force", 0.0),
                final_scale: val("e_atk_scale_end", 1.0),
                final_pull: val("e_force", 0.0),
            }
        }
        _ => unreachable!(),
    };
    let talent = &d["namedTalents"][0]["bb"];
    let legend = &d["namedTalents"][1]["bb"];
    let module = &d["traitBb"];
    let probability = n(talent, "prob", 0.0);
    let pen = n(module, "def_penetrate_fixed", 0.0);
    let atk = n(legend, "atk", 0.0);
    if pen > 0.0 || atk != 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "blkkgt:contract".into(),
            mods: vec![("defIgnoreFlat".into(), pen), ("atkPct".into(), atk)],
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Legend {
        probability,
        skill_probability: val("prob", probability),
        critical: n(talent, "atk_scale", 1.0),
        tremble: n(talent, "not_combat", 0.0),
        penetration: n(legend, "def_penetrate", 0.0),
        entry_tremble: n(legend, "not_combat", 0.0),
        cuts,
    }));
    unit.install_owned_hooks = Some(install_legend);
    Ok(())
}

fn hit(b: &mut Battle, i: usize, enemy: usize, scale: f64, path: DamagePath) {
    let mut event = DamageEvent::classified(
        Some(i), DamageType::Phys, b.actors()[i].attack() * scale,
        path,
        AttackType::Normal,
    );
    event.is_skill = true;
    event.tags = vec!["skill", "slash"];
    b.deal_damage(enemy, event);
}

fn slash(b: &mut Battle, i: usize, limit: usize, scale: f64, path: DamagePath) -> Vec<usize> {
    let targets = b.current_range_targets(i, true, false, None, limit);
    for &enemy in &targets {
        hit(b, i, enemy, scale, path);
    }
    targets
}

fn pull(b: &mut Battle, i: usize, force: f64, targets: Vec<usize>, finale: bool) {
    let to = if finale { b.actors()[i].position() } else { b.front(i) };
    for enemy in targets.into_iter().filter(|&j| b.actors()[j].alive).collect::<Vec<_>>() {
        b.pull_enemy(i, enemy, Pull { silenceable: finale, ..Pull::hook(force, to) });
    }
}

pub(super) fn install(h: &mut Hooks) {
    // S2 chooses its targets and cuts at the spell point.
    h.on_skill_spell.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Legend>() else {
            return;
        };
        let Cuts::Burst {
            grid,
            limit,
            scale,
            free,
            blocked,
        } = &c.cuts
        else {
            return;
        };
        let targets = b.grid_targets(i, grid, true);
        let (scale, free, blocked) = (*scale, *free, *blocked);
        for enemy in targets.into_iter().take(*limit) {
            let count = if b.actors()[enemy].blocker.is_some() {
                blocked
            } else {
                free
            };
            for _ in 0..count {
                if !b.actors()[enemy].alive {
                    break;
                }
                hit(b, i, enemy, scale, DamagePath::Melee);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Legend>() else {
            return;
        };
        match &c.cuts {
            Cuts::Attack | Cuts::Burst { .. } => {}
            Cuts::Draw {
                limit,
                count,
                interval,
                scale,
                pull: force,
                ..
            } => {
                let (limit, scale, duration) = (*limit, *scale, *count as f64 * interval + 1.0);
                let force = *force;
                let a = b.actor_mut(i);
                let state = a.content_mut().get_or_default::<Memory>();
                state.slashes = 1;
                state.slash_elapsed.reset();
                state.pulls = 1;
                state.pull_elapsed.reset();
                let mut buff = Buff::new("blkkgt:slashes", Value::Null);
                buff.flags = json!({"invulnerable": true});
                buff.left = duration;
                buff.source = Some(i);
                a.put(buff);
                slash(b, i, limit, scale, DamagePath::Melee);
                let targets = b.current_range_targets(i, true, false, None, limit);
                pull(b, i, force, targets, false);
            }
        }
    });
    h.on_skill_tick.on_kit::<Legend>(|b, i, _| {
        let dt = b.dt();
        let Some(Legend {
            cuts:
                Cuts::Draw {
                    limit,
                    count,
                    interval,
                    scale,
                    pull_interval,
                    pull: force,
                    ..
                },
            ..
        }) = b.actors()[i].unit_config::<Legend>()
        else {
            return;
        };
        let (limit, count, interval, scale, pull_interval, force) =
            (*limit, *count, *interval, *scale, *pull_interval, *force);
        let state = b.actor_mut(i).content_mut().get_or_default::<Memory>();
        let gained = state.slash_elapsed.advance_many(dt, Cadence::delayed(interval), count.saturating_sub(state.slashes));
        state.slashes += gained;
        let pulling = state.pulls < 3 && state.pull_elapsed.advance(dt, Cadence::delayed(pull_interval));
        if pulling {
            state.pulls += 1;
        }
        for _ in 0..gained {
            slash(b, i, limit, scale, DamagePath::Melee);
        }
        if pulling {
            let targets = b.current_range_targets(i, true, false, None, limit);
            pull(b, i, force, targets, false);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let Some(Legend {
            cuts:
                Cuts::Draw {
                    limit,
                    final_scale,
                    final_pull,
                    ..
                },
            ..
        }) = b.actors()[i].unit_config::<Legend>()
        else {
            return;
        };
        let (limit, scale, force) = (*limit, *final_scale, *final_pull);
        let a = b.actor_mut(i);
        a.remove("blkkgt:slashes");
        if a.alive {
            a.content_mut().get_or_default::<Memory>().finale = true;
            let targets = slash(b, i, limit, scale, DamagePath::Ranged);
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Memory>()
                .finale = false;
            pull(b, i, force, targets, true);
        }
    });
}

fn install_legend(b: &mut Battle, owner: usize) {
    let track_entry = b.actors()[owner]
        .unit_config::<Legend>()
        .unwrap()
        .entry_tremble
        > 0.;
    let h = b.hooks_mut();
    h.on_damage_hit
        .from_unit(owner, 0, false, |b, i, enemy, event| {
            if !b.actors()[enemy].is_enemy() {
                return;
            }
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Legend>() else {
                return;
            };
            if b.actors()[enemy].buffs().iter().any(|b| b.key == "tremble") {
                event.def_ignore_pct += c.penetration;
            }
            let probability = if a.active || a.content.get::<Memory>().is_some_and(|m| m.finale) {
                c.skill_probability
            } else {
                c.probability
            };
            let (critical, tremble) = (c.critical, c.tremble);
            if probability > 0.0 && (probability >= 1.0 || b.rng_draw() < probability) {
                event.amount *= critical;
                b.status(i, enemy, Status::Tremble, tremble);
            }
        });
    h.on_before_status
        .on_owned(owner, 0, false, |b, _, i, event| {
            if b.hook_owner() == Some(i)
                && matches!(event.status, Status::Stun | Status::Freeze)
                && b.actors()[i].active
                && b.actors()[i]
                    .unit_config::<Legend>()
                    .is_some_and(|c| matches!(c.cuts, Cuts::Draw { .. }))
            {
                event.cancel = true;
            }
        });
    if track_entry {
        h.on_tick.on_owned(owner, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            if !a.alive || a.hidden {
                return;
            }
            let duration = a.unit_config::<Legend>().unwrap().entry_tremble;
            for enemy in b.current_range_targets(i, false, true, None, 0) {
                if b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Memory>()
                    .seen
                    .insert(enemy)
                {
                    b.status(i, enemy, Status::Tremble, duration);
                }
            }
        });
    }
}
