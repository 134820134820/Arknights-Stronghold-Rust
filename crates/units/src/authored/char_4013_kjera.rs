use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};

const S2: &str = "skchr_kjera_2";
pub(super) const SKILLS: &[&str] = &["skcom_atk_up[3]", S2];

#[derive(Debug, Clone)]
struct Kjera {
    atk: f64,
    ground_atk: f64,
    ground_tiles: usize,
    funnel: Funnel,
    count: usize,
    chance: f64,
    cold: f64,
}

#[derive(Debug)]
struct Release {
    drones: Vec<(Option<usize>, Option<f64>)>,
    cd: f64,
    period: f64,
    ramp: Option<(usize, f64)>,
}

#[derive(Debug, Default)]
struct ActiveRelease(Option<Release>);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let atk = n(t, "atk", 0.);
    attack_bonus(skill, bb);
    let funnel = unit
        .profile
        .funnel
        .clone()
        .ok_or("Kjera funnel profile missing")?;
    if skill.id == S2 {
        skill.attack.suppress_funnel = true;
    }
    unit.install_owned_hooks = Some(install_owned);
    unit.kit_config = Some(std::sync::Arc::new(Kjera {
        atk,
        ground_atk: n(t, "kjera_t_1[high].atk", atk),
        ground_tiles: n(t, "cnt", 2.) as usize,
        funnel,
        count: 1 + n(bb, "attack@cnt", 0.).max(0.) as usize,
        chance: n(bb, "attack@prob", 0.),
        cold: n(bb, "attack@cold", 0.),
    }));
    Ok(())
}

fn cold(b: &mut Battle, i: usize, j: usize, chance: f64, duration: f64) {
    if b.actors()[j].alive && duration > 0. && b.rng_draw() < chance {
        b.status(i, j, Status::Cold, duration);
    }
}

fn tick(b: &mut Battle, i: usize) {
    let dt = b.dt();
    let Some(mut rel) = b
        .actor_mut(i)
        .content_mut()
        .get_mut::<ActiveRelease>()
        .and_then(|s| s.0.take())
    else {
        return;
    };
    // A dispatched funnel follows a valid target beyond the owner's range.
    for (lock, scale) in &mut rel.drones {
        if lock.is_some_and(|j| !b.can_target_with_profile(i, j)) {
            *lock = None;
            *scale = None;
        }
    }
    let period = b.actors()[i].attack_period();
    rel.cd = (rel.cd * reperiod(&mut rel.period, period) - dt).max(0.);
    if rel.cd <= 1e-9
        && rel.drones.iter().any(|(lock, _)| lock.is_none())
        && let Some(target) = idle_funnel_target(b, i, false)
    {
        for (lock, _) in &mut rel.drones {
            lock.get_or_insert(target);
        }
    }
    if rel.cd <= 1e-9 && rel.drones.iter().any(|(lock, _)| lock.is_some()) {
        let c = b.actors()[i].unit_config::<Kjera>().unwrap().clone();
        rel.cd = period;
        for (index, (lock, scale)) in rel.drones.iter_mut().enumerate() {
            let Some(j) = lock.filter(|&j| b.actors()[j].alive) else {
                continue;
            };
            let existing = *scale;
            let continued = rel
                .ramp
                .filter(|&(target, _)| index == 0 && target == j)
                .map(|(_, r)| r);
            let next = c.funnel.next_scale(existing.or(continued));
            *scale = Some(next);
            rel.ramp = None;
            let a = &b.actors()[i];
            let mut hit = DamageEvent::classified(
                Some(i),
                DamageType::Arts,
                a.s.atk * a.mul(simcore_engine::engine::Attr::AtkScaleMul) * next,
                DamagePath::Ranged,
                AttackType::Normal,
            );
            hit.is_skill = true;
            hit.tags = vec!["skill", "drone", "kjera:drone"];
            cold(b, i, j, c.chance, c.cold);
            b.deal_damage(j, hit);
        }
    }
    // A drone hit can end the skill in the middle of this function; the release then stays cleared.
    if b.actors()[i].active {
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<ActiveRelease>()
            .0 = Some(rel);
    }
}

fn install_owned(b: &mut Battle, unit: usize) {
    let h = b.hooks_mut();
    h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = b.actors()[i].unit_config::<Kjera>().unwrap();
        let ground = b
            .base_range_tiles_of(i)
            .filter(|&t| b.battlefield().low(t))
            .count();
        // The larger ATK bonus requires strictly more than the threshold number of lowland tiles in range.
        let atk = if ground > c.ground_tiles {
            c.ground_atk
        } else {
            c.atk
        };
        b.actor_mut(i)
            .put(Buff::new("talent:kjera_brow", json!({"atkPct":atk})));
    });
    super::tier3::install_funnel_prune(h, unit);
    h.on_damage_hit.from_unit(unit, 0, false, |b, i, j, d| {
        let a = &b.actors()[i];
        if !d.is_attack()
            || d.is_skill
            || d.tags
                .iter()
                .any(|tag| matches!(*tag, "addition" | "funnel" | "kjera:drone"))
            || a.content
                .get::<ActiveRelease>()
                .is_none_or(|rel| rel.0.is_none())
        {
            return;
        }
        let c = a.unit_config::<Kjera>().unwrap();
        cold(b, i, j, c.chance, c.cold);
    });
    h.on_skill_open.on_owned(unit, 0, false, |b, i, k| {
        if b.hook_owner() != Some(i) || k.id != S2 {
            return;
        }
        let a = b.actor_mut(i);
        let count = a.unit_config::<Kjera>().unwrap().count;
        let ramp = a.funnel_target();
        a.content_mut().get_or_default::<ActiveRelease>().0 = Some(Release {
            drones: vec![(None, None); count],
            cd: 0.,
            period: 0.,
            ramp,
        });
    });
    // Idle drones take the owner's target only when the shot is released.
    h.on_skill_attack_performed
        .on_owned(unit, 0, false, |b, i, targets| {
            if b.hook_owner() == Some(i)
                && let Some(&target) = targets.first()
                && let Some(rel) = b
                    .actor_mut(i)
                    .content_mut()
                    .get_mut::<ActiveRelease>()
                    .and_then(|state| state.0.as_mut())
            {
                for (lock, _) in &mut rel.drones {
                    lock.get_or_insert(target);
                }
            }
        });
    h.on_skill_tick.for_unit(unit, |b, i, k| {
        if k.id == S2 {
            tick(b, i);
        }
    });
    h.on_skill_end.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = b.actor_mut(i);
        let Some(rel) = a
            .content_mut()
            .get_mut::<ActiveRelease>()
            .and_then(|s| s.0.take())
        else {
            return;
        };
        let (target, scale) = rel.drones[0];
        a.set_funnel_target(target.zip(scale).or(rel.ramp));
    });
}
