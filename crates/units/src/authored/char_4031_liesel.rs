use super::*;
use simcore_engine::engine::{AttackType, Battle, DamageEvent};
use std::{cell::RefCell, collections::HashSet, rc::Rc};

pub(super) const SKILLS: &[&str] = &["skchr_liesel_1", "skchr_liesel_2"];
const SPLASH: f64 = 1.7;
const LAND: [f64; 3] = [1.2, 1.6, 2.0];

#[derive(Clone, Copy, Debug)]
struct Liesel {
    boost: Option<f64>,
    min_targets: f64,
    cast_scale: f64,
    cast_targets: usize,
    dot_scale: f64,
    dot_ticks: usize,
}

#[derive(Debug, Default)]
struct AttackBoost(bool);

#[derive(Debug)]
struct CastLock(f64);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let talent = &d["namedTalents"][0]["bb"];
    let bb = &d["skill"]["bb"];
    if skill.id == SKILLS[0] {
        skill.kind = instant_kind(skill.charges);
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        skill.attack.splash_radius = Some(SPLASH);
    } else {
        skill.kind = SkillKind::Instant;
    }
    unit.install_owned_hooks = num(&talent["damage_scale"]).map(|_| install_talent as _);
    unit.kit_config = Some(Rc::new(Liesel {
        boost: num(&talent["damage_scale"]),
        min_targets: n(talent, "min_target_cnt", 3.),
        cast_scale: n(bb, "atk_scale", 1.),
        cast_targets: n(bb, "max_target_cnt", 1.).max(1.) as usize,
        dot_scale: n(bb, "liesel_s_2[dot].atk_scale", 0.),
        dot_ticks: n(bb, "liesel_s_2[dot].duration", 0.).round() as usize,
    }));
    Ok(())
}

fn cast(b: &mut Battle, i: usize, cfg: Liesel) {
    let now = b.time();
    let targets: Vec<_> = b
        .current_range_targets(i, true, false, None, 0)
        .into_iter()
        .filter(|&j| {
            !b.actors()[j]
                .content
                .get::<CastLock>()
                .is_some_and(|lock| lock.0 > now + 1e-9)
        })
        .take(cfg.cast_targets)
        .collect();
    let cached_dot = b.actors()[i].s.atk * cfg.dot_scale;
    let dotted = Rc::new(RefCell::new(HashSet::new()));
    for (index, primary) in targets.into_iter().enumerate() {
        b.actor_mut(primary)
            .content_mut()
            .insert(CastLock(now + 1.5));
        let dotted = Rc::clone(&dotted);
        b.after_effect(LAND[index.min(LAND.len() - 1)], false, move |b| {
            let targets = b.centre_foes_in_radius(b.actors()[primary].position(), SPLASH);
            let boost = cfg
                .boost
                .filter(|_| targets.len() as f64 >= cfg.min_targets)
                .unwrap_or(1.);
            let amount = b.actors()[i].s.atk * cfg.cast_scale * boost;
            for j in std::iter::once(primary).chain(targets.into_iter().filter(|&j| j != primary)) {
                if !b.actors()[j].alive {
                    continue;
                }
                let mut hit = DamageEvent::new(Some(i), DamageType::Arts, amount);
                hit.tags = vec!["liesel:cast"];
                if j != primary {
                    hit.attack_type = AttackType::Splash;
                }
                b.deal_damage(j, hit);
                // The three strikes share one DoT per target, with ATK cached at cast.
                if cfg.dot_ticks > 0
                    && cfg.dot_scale > 0.
                    && b.actors()[j].alive
                    && dotted.borrow_mut().insert(j)
                {
                    let mut remaining = cfg.dot_ticks;
                    b.every_owned_effect(j, 1., false, move |b| {
                        if remaining == 0 || !b.actors()[j].alive {
                            return false;
                        }
                        let mut dot = DamageEvent::new(None, DamageType::Arts, cached_dot);
                        dot.credit = Some(i);
                        dot.tags = vec!["liesel:dot", "dot"];
                        b.deal_damage(j, dot);
                        remaining -= 1;
                        true
                    });
                }
            }
        });
    }
}

fn install_talent(b: &mut Battle, i: usize) {
    let h = b.hooks_mut();
    h.on_before_attack
        .on_owned(i, 0, false, |b, source, targets, _, profile| {
            if b.hook_owner() != Some(source) {
                return;
            }
            let actor = &b.actors()[source];
            let cfg = actor.unit_config::<Liesel>().unwrap();
            let radius = if profile.splash_radius > 0. {
                profile.splash_radius
            } else {
                actor
                    .unit_content()
                    .map(|unit| unit.profile.splash_radius)
                    .filter(|&radius| radius > 0.)
                    .unwrap_or(1.1)
            };
            let boost = targets.first().is_some_and(|&j| {
                b.centre_foes_in_radius(b.actors()[j].position(), radius)
                    .len() as f64
                    >= cfg.min_targets
            });
            b.actor_mut(source)
                .content_mut()
                .get_or_default::<AttackBoost>()
                .0 = boost;
        });
    h.on_damage_hit.on_owned(i, 0, false, |b, _, hit| {
        if let Some(i) = hit
            .source
            .filter(|&i| hit.is_attack && b.hook_owner() == Some(i))
        {
            let actor = &b.actors()[i];
            if actor
                .content
                .get::<AttackBoost>()
                .is_some_and(|state| state.0)
                && !hit
                    .tags
                    .iter()
                    .any(|tag| matches!(*tag, "dot" | "liesel:dot" | "liesel:cast"))
                && let Some(boost) = actor.unit_config::<Liesel>().and_then(|cfg| cfg.boost)
            {
                hit.multiplier *= boost;
            }
        }
    });
}

pub(super) fn install(h: &mut simcore_engine::engine::hooks::Hooks) {
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id == SKILLS[1]
            && let Some(cfg) = b.actors()[i].unit_config::<Liesel>().copied()
        {
            cast(b, i, cfg);
        }
    });
}
