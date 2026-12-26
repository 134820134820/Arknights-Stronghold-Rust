use super::*;
use simcore_engine::engine::{AttackPath, Battle, Buff, BuffTicker, DamageEvent};

pub(super) const SKILLS: &[&str] = &["skchr_liesel_1", "skchr_liesel_2"];
const SPLASH: f64 = 1.7;
/// Shots per S2 cast.
const SHOTS: usize = 3;
/// Flight time of each S2 shot in seconds; it hits when it stops.
const LIFE: [f64; SHOTS] = [1.2, 1.6, 2.0];
const BOLTS: [&str; SHOTS] =
    ["projectile_chr_liesel_s2_1", "projectile_chr_liesel_s2_2", "projectile_chr_liesel_s2_3"];
/// Seconds for which a target just hit is excluded.
const EXCLUDE: f64 = 1.5;
/// Seconds between damage pulses. The first pulse waits this long too.
const DOT_INTERVAL: f64 = 1.;

#[derive(Clone, Copy, Debug)]
struct Liesel {
    boost: Option<f64>,
    min_targets: f64,
    cast_scale: f64,
    dot_scale: f64,
    dot_duration: f64,
}

#[derive(Debug, Default)]
struct AttackBoost(bool);

/// S2's exclusion mark on a target: (Liesel, until).
#[derive(Debug, Default)]
struct CastLocks(Vec<(usize, f64)>);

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
    unit.kit_config = Some(std::sync::Arc::new(Liesel {
        boost: num(&talent["damage_scale"]),
        min_targets: n(talent, "min_target_cnt", 3.),
        cast_scale: n(bb, "atk_scale", 1.),
        dot_scale: n(bb, "liesel_s_2[dot].atk_scale", 0.),
        dot_duration: n(bb, "liesel_s_2[dot].duration", 0.),
    }));
    Ok(())
}

// S2 fires its three shots one frame apart. Each picks its single target when fired and skips enemies this
// Liesel has targeted within the last 1.5 s. A shot without a target is lost.
fn cast(b: &mut Battle, i: usize, cfg: Liesel) {
    let dt = b.dt();
    fire(b, i, cfg, 0);
    for shot in 1..SHOTS {
        b.after_effect(shot as f64 * dt, false, move |b| {
            if b.actors()[i].alive {
                fire(b, i, cfg, shot);
            }
        });
    }
}

fn fire(b: &mut Battle, i: usize, cfg: Liesel, shot: usize) {
    let now = b.time();
    let Some(primary) = b
        .current_range_targets(i, true, false, None, 0)
        .into_iter()
        .find(|&j| {
            !b.actors()[j]
                .content
                .get::<CastLocks>()
                .is_some_and(|locks| locks.0.iter().any(|&(source, until)| source == i && until > now + 1e-9))
        })
    else {
        return;
    };
    let locks = &mut b.actor_mut(primary).content_mut().get_or_default::<CastLocks>().0;
    locks.retain(|&(source, until)| source != i && until > now + 1e-9);
    locks.push((i, now + EXCLUDE));
    // S2's shot follows its target and hits only when it stops, at the end of its flight.
    b.after_projectile(BOLTS[shot], i, LIFE[shot], false, move |b| {
        let targets = b.foes_overlapping_circle(b.actors()[primary].position(), SPLASH);
        let boost = cfg
            .boost
            .filter(|_| targets.len() as f64 >= cfg.min_targets)
            .unwrap_or(1.);
        let atk = b.actors()[i].s.atk;
        let amount = atk * cfg.cast_scale * boost;
        for j in std::iter::once(primary).chain(targets.into_iter().filter(|&j| j != primary)) {
            if !b.actors()[j].alive {
                continue;
            }
            // A normal ranged hit on every target in the circle.
            let mut hit = DamageEvent::new(Some(i), DamageType::Arts, amount);
            hit.tags = vec!["liesel:cast"];
            hit.path = Some(AttackPath::Ranged);
            if j != primary {
                hit.off_target = true;
            }
            b.deal_damage(j, hit);
            if cfg.dot_duration > 0. && cfg.dot_scale > 0. && b.actors()[j].alive {
                dot(b, i, j, atk * cfg.dot_scale, cfg.dot_duration);
            }
        }
    });
}

/// Damage over time, one per Liesel on a target. A new hit while it runs raises the time left to at
/// least `duration`, keeps the pulse's phase and takes the ATK snapshot again.
fn dot(b: &mut Battle, i: usize, j: usize, amount: f64, duration: f64) {
    let key = format!("liesel:dot:{}", i + 1);
    let target = b.actor_mut(j);
    if let Some(mut buff) = target.buffs().iter().find(|buff| buff.key == key).cloned() {
        buff.left = buff.left.max(duration);
        if let Some(ticker) = buff.ticker.as_mut() {
            ticker.data = amount;
        }
        target.put(buff);
    } else {
        let mut buff = Buff::new(&key, Value::Null);
        buff.left = duration;
        buff.source = Some(i);
        buff.ticker = Some(BuffTicker {
            interval: DOT_INTERVAL,
            acc: 0.,
            data: amount,
            tick: dot_tick,
        });
        target.put(buff);
    }
}

/// Arts damage, fixed when the effect was applied.
fn dot_tick(b: &mut Battle, j: usize, buff: &Buff) {
    let Some(amount) = buff.ticker.as_ref().map(|t| t.data) else { return };
    let mut dot = DamageEvent::sourceless(DamageType::Arts, amount, buff.source, buff.source);
    dot.tags = vec!["liesel:dot", "dot"];
    b.deal_damage(j, dot);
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
                b.foes_overlapping_circle(b.actors()[j].position(), radius)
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
    h.on_skill_spell.on(0, false, |b, i, skill| {
        if skill.id == SKILLS[1]
            && let Some(cfg) = b.actors()[i].unit_config::<Liesel>().copied()
        {
            cast(b, i, cfg);
        }
    });
}
