use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Grant, RadiusOrder, ReturningAttack};
use simcore_model::projectile_flight;

const S1: &str = "skchr_brigid_1";
const S2: &str = "skchr_brigid_2";
const DODGE: &str = "brigid:dodge";
pub(super) const SKILLS: &[&str] = &[S1, S2];

#[derive(Debug, Clone, Copy)]
enum Onward {
    Bounce(usize),
    Cut {
        sluggish: f64,
        interval: f64,
        ticks: usize,
        scale: f64,
        return_delay: f64,
    },
}

#[derive(Debug, Clone, Copy)]
struct Brigid {
    onward: Onward,
    dodge_hits: usize,
    dodge: f64,
}

#[derive(Debug, Default)]
struct DamageCount(usize);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    skill.attack.enabled = true;
    let onward = if skill.id == S1 {
        skill.kind = SkillKind::Instant;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        Onward::Bounce((n(bb, "times", 0.) as usize).saturating_sub(1))
    } else {
        skill.kind = SkillKind::Duration;
        attack_bonus(skill, bb);
        let interval = n(bb, "attack@interval", 0.);
        Onward::Cut {
            sluggish: n(bb, "attack@sluggish", 0.),
            interval,
            ticks: if interval > 0. {
                (n(bb, "attack@cut_duration", 0.) / interval)
                    .round()
                    .max(0.) as usize
            } else {
                0
            },
            scale: n(bb, "attack@cut_scale", 1.),
            return_delay: n(bb, "attack@projectile_delay_time", 1.),
        }
    };
    unit.install_owned_hooks = Some(install_brigid);
    unit.kit_config = Some(std::sync::Arc::new(Brigid {
        onward,
        dodge_hits: n(talent, "trigger_damage_count", 1.).max(1.) as usize,
        dodge: n(talent, "prob", 0.),
    }));
    Ok(())
}

// S1's next bounce: prefer a target not hit yet, then the smallest centre distance.
fn bounce(
    battle: &mut Battle,
    unit: usize,
    flight: ReturningAttack,
    previous: Option<usize>,
    point: (f64, f64),
    mut seen: Vec<usize>,
    left: usize,
) {
    const RING: f64 = 1.7; // radius the bounce looks for its next target in
    if let Some(target) = previous {
        seen.push(target);
    }
    let next = if left > 0 {
        let distance = |target: usize| {
            let (x, y) = battle.actors()[target].position();
            let (dx, dy) = (x - point.0, y - point.1);
            dx * dx + dy * dy
        };
        battle
            .ordered_overlapping_foes(point, RING, previous.as_slice(), RadiusOrder::Nearest)
            .into_iter()
            .min_by(|&a, &b| {
                seen.contains(&a)
                    .cmp(&seen.contains(&b))
                    .then_with(|| distance(a).total_cmp(&distance(b)))
                    .then_with(|| {
                        battle.actors()[a]
                            .deployment()
                            .cmp(&battle.actors()[b].deployment())
                    })
            })
    } else {
        None
    };
    if let Some(next) = next {
        battle.projectile_from(
            unit,
            point,
            next,
            projectile_flight::flight("projectile_chr_brigid_s1").rebound,
            true,
            move |battle, target, x, y| {
                if let Some(target) = target {
                    flight.hit(battle, target, (x, y));
                }
                bounce(
                    battle,
                    unit,
                    flight.clone(),
                    target,
                    (x, y),
                    seen.clone(),
                    left - 1,
                );
            },
        );
    } else {
        flight.come_back(battle, point);
    }
}

fn install_brigid(battle: &mut Battle, unit: usize) {
    let cfg = *battle.actors()[unit].unit_config::<Brigid>().unwrap();
    let hooks = battle.hooks_mut();
    if matches!(cfg.onward, Onward::Cut { .. }) {
        hooks.on_death.on_owned(unit, 0, false, |b, i| {
            if b.hook_owner() == Some(i) {
                for j in 0..b.actors().len() {
                    b.withdraw_strongest(j, CUT, i);
                }
            }
        });
    }
    if cfg.dodge > 0. {
        // Clear the previous deployment's dodge.
        hooks.on_deploy.on_owned(unit, 0, false, |battle, unit, _| {
            if battle.hook_owner() == Some(unit) {
                let actor = battle.actor_mut(unit);
                actor.content_mut().insert(DamageCount::default());
                actor.remove(DODGE);
            }
        });
        // Grant the dodge once, after the configured number of hits.
        hooks
            .on_damage_output
            .from_unit(unit, 0, false, |battle, unit, _, damage, amount| {
                let actor = battle.actor_mut(unit);
                let cfg = *actor.unit_config::<Brigid>().unwrap();
                if !actor.is_alive()
                    || *amount <= 0.
                    || damage.kind == DamageType::Element
                    || damage.tags.contains(&"hpLoss")
                    || actor.buffs().iter().any(|b| b.key == DODGE)
                {
                    return;
                }
                let count = actor.content_mut().get_or_default::<DamageCount>();
                count.0 += 1;
                if count.0 == cfg.dodge_hits {
                    let mut buff = Buff::new(DODGE, json!({"dodgePhys": cfg.dodge}));
                    buff.persist = true;
                    actor.put(buff);
                }
            });
    }
}

const CUT: &str = "brigid:cut";

fn cut(battle: &mut Battle, target: usize, buff: &Buff) {
    let (Some(unit), Some(clock)) = (buff.source, buff.ticker) else { return };
    let actor = &battle.actors()[unit];
    if !actor.is_alive() {
        return;
    }
    if !battle.actors()[target].is_selectable_foe() {
        battle.withdraw_strongest(target, CUT, unit);
        return;
    }
    let mut damage = battle.unit_attack(unit).damage(
        DamageType::Phys, actor.attack() * clock.data,
        DamagePath::Ranged,
        AttackType::Normal,
    );
    damage.is_skill = true;
    damage.tags.push(CUT);
    battle.deal_damage(target, damage);
}

pub(super) fn install(hooks: &mut Hooks) {
    // An S2 attack carries its slow with it once fired.
    hooks
        .on_attack_buffs
        .on(0, false, |battle, unit, target, impact| {
            if impact.is_skill()
                && let Some(Brigid {
                    onward: Onward::Cut { sluggish, .. },
                    ..
                }) = battle.actors()[unit].unit_config::<Brigid>().copied()
                && sluggish > 0.
                && battle.actors()[target].is_alive()
            {
                battle.apply_status(
                    Some(unit),
                    target,
                    simcore_engine::engine::StatusEvent::new(Status::Sluggish, sluggish),
                );
            }
        });
    // In S1 and S2 the skill decides every leg of the boomerang after the first impact.
    hooks
        .on_boomerang_onward
        .on(0, false, |battle, unit, flight, target, point, handled| {
            if !flight.is_skill() {
                return;
            }
            let Some(cfg) = battle.actors()[unit].unit_config::<Brigid>().copied() else {
                return;
            };
            *handled = true;
            match cfg.onward {
                Onward::Bounce(left) => bounce(
                    battle,
                    unit,
                    flight.clone(),
                    target,
                    point,
                    Vec::new(),
                    left,
                ),
                Onward::Cut {
                    interval,
                    ticks,
                    scale,
                    return_delay,
                    ..
                } => {
                    if !flight.home(battle) { return }
                    let flight = flight.clone();
                    let Some(target) = target else {
                        flight.come_back(battle, point);
                        return;
                    };
                    if ticks > 0 {
                        let clock = Cadence::delayed(interval).ticker(scale, cut);
                        battle.apply_strongest_ticking(target, CUT, interval * ticks as f64, Grant::unranked(0.),
                            Value::Null, Some(unit), Some(clock));
                    }
                    let start = battle.time();
                    let mut at = point;
                    battle.schedule_periodic(Cadence::delayed(battle.dt()), Some(unit), move |battle| {
                        let actor = &battle.actors()[target];
                        let held = actor.is_selectable_foe();
                        if held {
                            at = actor.position();
                        }
                        if held && battle.time() - start + 1e-9 < return_delay {
                            return true;
                        }
                        flight.come_back(battle, at);
                        false
                    });
                }
            }
        });
}
