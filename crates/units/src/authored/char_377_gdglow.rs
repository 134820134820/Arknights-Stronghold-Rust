use super::*;
use simcore_engine::engine::{Attr, Battle, DamageEvent, Flag, hooks::Hooks};

const S1: &str = "skchr_gdglow_1";
const S2: &str = "skchr_gdglow_2";
const S3: &str = "skchr_gdglow_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Debug)]
struct Goldenglow {
    funnel: Funnel,
    count: usize,
    probability: f64,
    blast_scale: f64,
    sluggish: f64,
    max_stack: usize,
    autonomous: bool,
}

#[derive(Debug, Default, Clone)]
struct Drone {
    lock: Option<usize>,
    cooldown: f64,
}

#[derive(Debug, Default)]
struct Drones {
    active: Vec<Drone>,
    stacks: Vec<usize>,
    /// Each drone keeps its last target and scale between skills. The first drone shares the ordinary attack’s scale.
    ramps: Vec<Option<(usize, f64)>>,
    cast: f64,
    period: f64,
}

fn ramp(b: &mut Battle, unit: usize, slot: usize, target: usize, funnel: &Funnel) -> f64 {
    let held = if slot == 0 {
        b.actors()[unit].funnel_target()
    } else {
        b.actor_mut(unit)
            .content_mut()
            .get_or_default::<Drones>()
            .ramps[slot]
    };
    let scale = funnel.next_scale(held.filter(|held| held.0 == target).map(|held| held.1));
    let next = Some((target, scale));
    if slot == 0 {
        b.actor_mut(unit).set_funnel_target(next);
    } else {
        b.actor_mut(unit)
            .content_mut()
            .get_or_default::<Drones>()
            .ramps[slot] = next;
    }
    scale
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    attack_bonus(skill, bb);
    if skill.id == S1 {
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
    } else if skill.id == S2 {
        skill.kind = SkillKind::Toggle;
        skill.rule = SkillTrigger::SpFull;
        skill.range = grid(&d["skill"]["rangeGrid"]);
    } else {
        skill.kind = SkillKind::Duration;
        skill.range = Some(whole_field_grid());
    }
    // S1/S2 emit a speed-10 body projectile, and the kit drives both funnels.
    skill.attack.no_attack = skill.id == S3;
    if skill.id != S3 {
        skill.attack.suppress_funnel = true;
    }
    let talent = &d["namedTalents"];
    unit.talents.push(Talent::Permanent {
        key: "talent:gdglow:pen".into(),
        mods: vec![(
            "resIgnoreFlat".into(),
            n(&talent[1]["bb"], "magic_resist_penetrate_fixed", 0.),
        )],
    });
    let t = &talent[0]["bb"];
    unit.kit_config = Some(std::sync::Arc::new(Goldenglow {
        funnel: unit
            .profile
            .funnel
            .clone()
            .ok_or("Goldenglow funnel profile missing")?,
        count: 1 + n(bb, "attack@cnt", 0.).max(0.) as usize,
        probability: n(t, "attack@prob", 0.),
        blast_scale: n(t, "attack@atk_scale_2", 0.),
        sluggish: n(bb, "attack@sluggish", 0.),
        max_stack: n(t, "attack@max_stack_cnt", 40.).max(1.) as usize,
        autonomous: skill.id == S3,
    }));
    Ok(())
}

fn drone_hit(
    b: &mut Battle,
    unit: usize,
    drone: &mut Drone,
    slot: usize,
    target: usize,
    c: &Goldenglow,
) {
    // A successful roll makes this drone's shot explode, which ends the shot.
    let blast = if c.probability > 0. && c.blast_scale > 0. {
        let k = b
            .actor_mut(unit)
            .content_mut()
            .get_or_default::<Drones>()
            .stacks[slot];
        // chance consumes a draw even when the scaled probability reaches one.
        let blast = k > c.max_stack || b.rng_draw() < (c.probability * k as f64).min(1.);
        b.actor_mut(unit)
            .content_mut()
            .get_or_default::<Drones>()
            .stacks[slot] = if blast { 1 } else { k + 1 };
        blast
    } else {
        false
    };
    if !blast {
        let ramp = ramp(b, unit, slot, target, &c.funnel);
        let actor = &b.actors()[unit];
        let mut hit = DamageEvent::classified(
            Some(unit),
            DamageType::Arts,
            actor.s.atk * actor.mul(Attr::AtkScaleMul) * ramp,
            DamagePath::Ranged,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.tags = vec!["skill", "drone", "gdglow:drone"];
        b.deal_damage(target, hit);
        if c.sluggish > 0. && b.actors()[target].alive {
            b.status(unit, target, Status::Sluggish, c.sluggish);
        }
        return;
    }
    drone.lock = None;
    // The exploding funnel hits a 1.1-tile circle. Keep enemy insertion order.
    let mut victims = b.foes_overlapping_circle(b.actors()[target].position(), 1.1);
    victims.retain(|&j| !b.actors()[j].stealthed());
    for j in victims {
        // Sleeping enemies stay among the victims: the damage is refused by the sleep, the 停顿 still lands.
        if b.actors()[j].alive {
            let mut hit = DamageEvent::classified(
                Some(unit),
                DamageType::Arts,
                b.actors()[unit].s.atk * c.blast_scale,
                DamagePath::NotApplicable,
                AttackType::Normal,
            );
            hit.is_skill = true;
            hit.tags = vec!["skill", "gdglow:blast"];
            b.deal_damage(j, hit);
            if c.sluggish > 0. && b.actors()[j].alive {
                b.status(unit, j, Status::Sluggish, c.sluggish);
            }
        }
    }
}

fn lost(b: &Battle, unit: usize, target: usize) -> bool {
    !b.can_target_with_profile(unit, target) || b.actors()[target].flag(Flag::Sleep)
}

fn tick(b: &mut Battle, unit: usize) {
    let dt = b.dt();
    let Some(c) = b.actors()[unit].unit_config::<Goldenglow>().cloned() else {
        return;
    };
    let period = b.actors()[unit].attack_period();
    let state = b.actor_mut(unit).content_mut().get_or_default::<Drones>();
    let mut drones = std::mem::take(&mut state.active);
    let ratio = reperiod(&mut state.period, period);
    state.cast = (state.cast * ratio - dt).max(0.);
    if c.autonomous && state.cast <= 1e-9 {
        if let Some(target) = idle_funnel_target(b, unit, true) {
            if !cannot_attack(b, unit) {
                b.actor_mut(unit)
                    .content_mut()
                    .get_or_default::<Drones>()
                    .cast = period;
            }
            for drone in &mut drones {
                if drone.lock.is_none_or(|j| lost(b, unit, j)) {
                    drone.lock = Some(target);
                }
            }
        }
    }
    for (slot, drone) in drones.iter_mut().enumerate() {
        if !b.actors()[unit].alive || !b.actors()[unit].active {
            return;
        }
        drone.cooldown = (drone.cooldown * ratio - dt).max(0.);
        if drone.lock.is_some_and(|j| lost(b, unit, j)) {
            drone.lock = None;
        }
        if drone.lock.is_none() && !c.autonomous && drone.cooldown <= 1e-9 {
            drone.lock = idle_funnel_target(b, unit, false);
        }
        if let Some(j) = drone.lock.filter(|_| drone.cooldown <= 1e-9) {
            drone.cooldown = period;
            drone_hit(b, unit, drone, slot, j, &c);
        }
    }
    if b.actors()[unit].alive && b.actors()[unit].active {
        b.actor_mut(unit)
            .content_mut()
            .get_or_default::<Drones>()
            .active = drones;
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Goldenglow>() {
            let count = c.count;
            let state = b.actor_mut(i).content_mut().get_or_default::<Drones>();
            state.stacks = vec![1; count];
            state.ramps = vec![None; count];
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Goldenglow>() {
            let count = c.count;
            let state = b.actor_mut(i).content_mut().get_or_default::<Drones>();
            state.active = vec![Drone::default(); count];
            state.cast = 0.;
        }
    });
    // When the main shot is fired, idle drones lock on to its target.
    h.on_skill_attack_performed.on(0, false, |b, i, targets| {
        if let Some(&target) = targets.first()
            && let Some(state) = b.actor_mut(i).content_mut().get_mut::<Drones>()
        {
            for drone in &mut state.active {
                if drone.lock.is_none() {
                    drone.lock = Some(target);
                }
            }
        }
    });
    h.on_skill_tick.on_kit::<Goldenglow>(|b, i, _| tick(b, i));
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(drones) = b.actor_mut(i).content_mut().get_mut::<Drones>() {
            drones.active.clear();
        }
    });
}
