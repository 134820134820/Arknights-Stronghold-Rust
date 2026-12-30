use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackType, Attr, Battle, Buff, DamageEvent, Flag, SpGainOptions, SpSource,
};
use simcore_model::math::{atan2, cos, hypot, sin};
use std::{cell::RefCell, rc::Rc};

const S1: &str = "skchr_whitw2_1";
const S2: &str = "skchr_whitw2_2";
const S3: &str = "skchr_whitw2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

// Flight curves of the wolves: spread, chase, side reappearance and orbit.
const SPREAD: Flight = Flight {
    initial: 0.1,
    acceleration: 1.9,
    maximum: 2.,
};
const CHASE: Flight = Flight {
    initial: 2.,
    acceleration: 1.,
    maximum: 4.,
};
const REAPPEAR_HALF_SIDE: f64 = 0.75;
const ORBIT_RADIUS: f64 = 0.9;
const ORBIT_SPEED: f64 = 1.;
// Pulse, slow and wolf timings, in seconds.
const PULSE_INTERVAL: f64 = 1.;
const WOLF_INTERVAL: f64 = 1.;

#[derive(Clone, Copy, Debug)]
struct Flight {
    initial: f64,
    acceleration: f64,
    maximum: f64,
}

#[derive(Clone, Copy, Debug)]
struct Lappland {
    extra_drones: usize,
    spread_time: f64,
    radius: f64,
    scale: f64,
    fear: f64,
    fear_probability: f64,
    slow: f64,
    stage_interval: f64,
    ramp_cap: f64,
    silence: f64,
}

#[derive(Debug, Default)]
struct State {
    wolf_stage: usize,
    formation: Option<Rc<RefCell<Formation>>>,
}

#[derive(Debug, Default)]
struct HonorDeployment(u32);

#[derive(Debug, Default)]
struct Formation {
    drones: Vec<Drone>,
}

#[derive(Clone, Copy, Debug)]
enum Leg {
    Spread,
    Seek,
    Chase(usize),
    Lock(usize),
}

#[derive(Debug)]
struct Drone {
    position: (f64, f64),
    heading: (f64, f64),
    speed: f64,
    age: f64,
    leg: Leg,
    cooldown: f64,
    ramp: Option<(usize, f64)>,
    orbit: Option<(f64, f64)>,
}

const HONOR_SP: &str = "whitw2:honorSp";
const HONOR_ASPD: &str = "whitw2:honorAspd";

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let wolf = &d["namedTalents"][0]["bb"];
    let honor = &d["namedTalents"][1]["bb"];
    skill.ally_targets = Some(false);
    attack_bonus(skill, bb);
    // The body always owns one ranged attack. Only the funnels use their own selectors.
    skill.attack.enabled = true;
    skill.attack.hits = Some(1);
    skill.attack.suppress_funnel = true;
    match skill.id.as_str() {
        S1 => skill.kind = SkillKind::Toggle,
        S2 => skill.range = grid(&d["skill"]["rangeGrid"]),
        _ => {}
    }
    for (key, name) in [(HONOR_SP, "sp"), (HONOR_ASPD, "attack_speed")] {
        unit.talents.push(Talent::RosterValue {
            key,
            value: n(honor, name, 0.),
            covers: |id, nation, _| super::group_tag::in_group(id, nation, "siracusa"),
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Lappland {
        extra_drones: n(bb, "attack@cnt", 0.).floor().max(0.) as usize,
        spread_time: n(bb, "attack@times", 1.3).max(0.),
        radius: n(bb, "attack@range_radius", 0.9),
        scale: n(bb, "attack@magic_atk_scale", 1.),
        fear: n(bb, "attack@fear", 0.),
        fear_probability: n(bb, "attack@prob", 0.),
        slow: n(bb, "attack@move_speed", 0.),
        stage_interval: n(wolf, "interval", 20.).max(1.),
        ramp_cap: n(wolf, "scale", 1.),
        silence: n(wolf, "attack@silence_duration", 0.),
    }));
    unit.install_owned_hooks = Some(install_lappland);
    unit.funnel_attachment = Some(silence);
    unit.attack_hit_count = Some(|state, hits| {
        hits + usize::from(state.get::<State>().is_some_and(|s| s.wolf_stage == 3))
    });
    Ok(())
}

fn wave_size(b: &Battle, i: usize, c: Lappland) -> usize {
    let extra = b.actors()[i]
        .content()
        .get::<State>()
        .is_some_and(|s| s.wolf_stage == 3);
    1 + c.extra_drones + usize::from(extra)
}

fn release(a: &Actor, drones: &mut Vec<Drone>, count: usize) {
    let (y, x) = match a.direction() {
        "UP" => (1., 0.),
        "LEFT" => (0., -1.),
        "DOWN" => (-1., 0.),
        _ => (0., 1.),
    };
    let angle = atan2(y, x);
    for i in 0..count {
        let heading = angle + (std::f64::consts::TAU * i as f64) / count as f64;
        drones.push(Drone {
            position: a.position(),
            heading: (cos(heading), sin(heading)),
            speed: SPREAD.initial,
            age: 0.,
            leg: Leg::Spread,
            cooldown: 0.,
            ramp: if drones.is_empty() { a.funnel_target() } else { None },
            orbit: None,
        });
    }
}

impl Drone {
    fn accelerate(&mut self, dt: f64, flight: Flight) -> f64 {
        let speed = (self.speed + flight.acceleration * dt).min(flight.maximum);
        let distance = ((self.speed + speed) / 2.) * dt;
        self.speed = speed;
        distance
    }

    fn advance(&mut self, distance: f64) {
        self.position.0 += self.heading.0 * distance;
        self.position.1 += self.heading.1 * distance;
    }

    fn circle(&mut self, dt: f64) {
        let (x, y) = self.position;
        let (hx, hy) = self.heading;
        let (cx, cy) = *self
            .orbit
            .get_or_insert((x - hy * ORBIT_RADIUS, y + hx * ORBIT_RADIUS));
        let angle = atan2(y - cy, x - cx) + (ORBIT_SPEED / ORBIT_RADIUS) * dt;
        let (s, c) = (sin(angle), cos(angle));
        self.position = (cx + ORBIT_RADIUS * c, cy + ORBIT_RADIUS * s);
        self.heading = (-s, c);
    }
}

fn selectable(a: &Actor) -> bool {
    a.is_area_target() && !a.stealthed() && !a.flag(Flag::Sleep)
}

fn pick(b: &Battle, i: usize, d: &Drone) -> Option<usize> {
    let (x, y) = d.position;
    let (ux, uy) = b.actors()[i].position();
    let mut best = None;
    let (mut near_drone, mut near_caster) = (f64::INFINITY, f64::INFINITY);
    for (j, a) in b.actors().iter().enumerate().filter(|(_, a)| selectable(a)) {
        let (ax, ay) = a.position();
        let de = hypot(ax - x, ay - y);
        let dh = hypot(ax - ux, ay - uy);
        if de < near_drone - 1e-9 || (de <= near_drone + 1e-9 && dh < near_caster - 1e-9) {
            best = Some(j);
            near_drone = de;
            near_caster = dh;
        }
    }
    best
}

fn fly(b: &mut Battle, i: usize, c: Lappland, d: &mut Drone) {
    let dt = b.dt();
    d.cooldown = (d.cooldown - dt).max(0.);
    if matches!(d.leg, Leg::Spread) {
        let distance = d.accelerate(dt, SPREAD);
        d.advance(distance);
        d.age += dt;
        if d.age + 1e-9 < c.spread_time {
            return;
        }
        d.leg = Leg::Seek;
    }
    match d.leg {
        Leg::Lock(j) if !selectable(&b.actors()[j]) => {
            let (x, y) = b.actors()[j].position();
            let r = -REAPPEAR_HALF_SIDE + 2. * REAPPEAR_HALF_SIDE * b.rng_draw();
            let c = -REAPPEAR_HALF_SIDE + 2. * REAPPEAR_HALF_SIDE * b.rng_draw();
            let (dr, dc) = match b.actors()[i].direction() {
                "UP" => (c, -r),
                "LEFT" => (-r, -c),
                "DOWN" => (-c, r),
                _ => (r, c),
            };
            d.position = (x + dc, y + dr);
            d.leg = Leg::Seek;
        }
        Leg::Chase(j) if !selectable(&b.actors()[j]) => d.leg = Leg::Seek,
        _ => {}
    }
    if matches!(d.leg, Leg::Seek) {
        let Some(j) = pick(b, i, d) else {
            d.circle(dt);
            return;
        };
        d.leg = Leg::Chase(j);
        d.speed = CHASE.initial;
        d.orbit = None;
    }
    let target = match d.leg {
        Leg::Chase(j) => {
            let distance = d.accelerate(dt, CHASE);
            let (x, y) = b.actors()[j].position();
            let (dx, dy) = (x - d.position.0, y - d.position.1);
            let norm = hypot(dx, dy);
            if norm > distance + 1e-9 {
                d.heading = (dx / norm, dy / norm);
                d.advance(distance);
                return;
            }
            d.leg = Leg::Lock(j);
            if c.fear > 0. {
                b.status(i, j, Status::Fear, c.fear);
            }
            j
        }
        Leg::Lock(j) => j,
        _ => return,
    };
    strike(b, i, c, d, target);
}

fn silence(b: &mut Battle, i: usize, target: usize) {
    let a = &b.actors()[i];
    if a.content().get::<State>().is_some_and(|s| s.wolf_stage >= 2)
        && let Some(c) = a.unit_config::<Lappland>().filter(|c| c.silence > 0.)
    {
        b.status(i, target, Status::Silence, c.silence);
    }
}

fn strike(b: &mut Battle, i: usize, c: Lappland, d: &mut Drone, target: usize) {
    d.position = b.actors()[target].position();
    if d.cooldown > 1e-9 || !selectable(&b.actors()[target]) || !b.actors()[i].is_alive() {
        return;
    }
    let a = b.actor_mut(i);
    d.cooldown = a.attack_period();
    let Some(funnel) = a.funnel_profile() else {
        return;
    };
    let scale = funnel.next_scale(d.ramp.filter(|&(j, _)| j == target).map(|(_, v)| v));
    d.ramp = Some((target, scale));
    let mut damage = DamageEvent::classified(
        Some(i),
        DamageType::Arts,
        a.attack() * a.mul(Attr::AtkScaleMul) * scale,
        DamagePath::Ranged,
        AttackType::Normal,
    );
    damage.tags = vec!["droneAttack"];
    b.deal_funnel_damage(target, damage);
    if c.fear_probability > 0. && b.actors()[target].is_alive() && b.rng_draw() < c.fear_probability {
        b.status(i, target, Status::Fear, c.fear);
    }
}

fn near_drones(b: &Battle, drones: &[Drone], radius: f64) -> Vec<usize> {
    let mut nearby = Vec::new();
    for d in drones {
        for j in b.foes_overlapping_circle(d.position, radius) {
            if selectable(&b.actors()[j]) && !nearby.contains(&j) {
                nearby.push(j);
            }
        }
    }
    nearby
}

/// The enemies the wolf drones hover over are slowed while they do.
fn hold_slow(b: &mut Battle, i: usize, c: Lappland) {
    let a = &b.actors()[i];
    let formation =
        a.content().get::<State>().filter(|_| a.is_alive()).and_then(|s| s.formation.clone());
    let foes = formation.map_or_else(Vec::new, |f| near_drones(b, &f.borrow().drones, c.radius));
    const KEY: &str = "whitw2:slow";
    b.lease_aura(0..b.actors().len(), KEY, Some(KEY), Some(i), |_, j| foes.contains(&j), || {
        let mut buff = Buff::new(KEY, json!({"moveMul":(1. + c.slow).max(0.)}));
        buff.source = Some(i);
        buff.ticker = Some(Cadence::immediate(PULSE_INTERVAL).ticker(c.scale, drone_pulse));
        buff
    });
}

fn drone_pulse(b: &mut Battle, j: usize, buff: &Buff) {
    let Some(i) = buff.source else { return };
    if b.actors()[i].is_alive() && b.actors()[j].is_alive() {
        let amount = b.actors()[i].attack() * buff.ticker.unwrap().data;
        let mut damage = DamageEvent::classified(
            Some(i), DamageType::Arts, amount,
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        damage.tags = vec!["skill", "drone", "dot"];
        damage.is_skill = true;
        b.deal_damage(j, damage);
    }
}

fn formation_tick(b: &mut Battle, i: usize, c: Lappland, skill: &str) {
    let Some(formation) = b.actors()[i]
        .content()
        .get::<State>()
        .and_then(|s| s.formation.clone())
    else {
        return;
    };
    let on_field = |b: &Battle| {
        let a = &b.actors()[i];
        a.is_alive()
            && a.content()
                .get::<State>()
                .and_then(|s| s.formation.as_ref())
                .is_some_and(|f| Rc::ptr_eq(f, &formation))
    };
    let mut f = formation.borrow_mut();
    let additional = wave_size(b, i, c).saturating_sub(f.drones.len());
    release(&b.actors()[i], &mut f.drones, additional);
    for d in &mut f.drones {
        if !on_field(b) {
            return;
        }
        if skill == S3 {
            fly(b, i, c, d);
        } else {
            remote(b, i, c, d, skill == S1);
        }
    }
    if on_field(b) {
        b.actor_mut(i).set_funnel_target(f.drones[0].ramp);
    }
}

fn remote(b: &mut Battle, i: usize, c: Lappland, d: &mut Drone, stationary: bool) {
    d.cooldown = (d.cooldown - b.dt()).max(0.);
    let still = |a: &Actor| {
        selectable(a)
            && (a.blocker().is_some()
                || !a.is_moving()
                || a.movement_speed() <= 0.
                || [
                    Flag::Stun,
                    Flag::Freeze,
                    Flag::Bind,
                    Flag::Sleep,
                    Flag::NoMove,
                ]
                .into_iter()
                .any(|f| a.flag(f)))
    };
    if let Leg::Lock(j) = d.leg {
        if selectable(&b.actors()[j]) && (!stationary || still(&b.actors()[j])) {
            strike(b, i, c, d, j);
            return;
        }
        d.leg = Leg::Seek;
    }
    if d.cooldown > 1e-9 {
        return;
    }
    let candidates = if stationary {
        b.actors().iter().enumerate()
            .filter(|(_, a)| still(a))
            .map(|(j, _)| j)
            .collect()
    } else {
        b.attack_range_candidates(i)
    };
    if !candidates.is_empty() {
        let j = candidates[(b.rng_draw() * candidates.len() as f64) as usize];
        d.leg = Leg::Lock(j);
        strike(b, i, c, d, j);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, initial| {
        if (!initial || !b.actors()[i].has_carried_skill_points())
            && let Some(sp) = b.roster_value(i, HONOR_SP)
        {
            b.gain_skill_points(i, sp, SpSource::Talent, SpGainOptions::default());
        }
    });
    h.on_skill_start.on(0, false, |b, i, skill| {
        if skill.cast_event_only {
            return;
        }
        let Some(speed) = b.roster_value(i, HONOR_ASPD) else {
            return;
        };
        let a = b.actor_mut(i);
        let deployment = a.deployment();
        let state = a.content_mut().get_or_default::<HonorDeployment>();
        if state.0 != deployment {
            state.0 = deployment;
            a.put(Buff::new("whitw2:honor", json!({"aspd":speed})));
        }
    });
}

fn install_lappland(b: &mut Battle, owner: usize) {
    let c = *b.actors()[owner].unit_config::<Lappland>().unwrap();
    b.hooks_mut()
        .on_deploy
        .on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                let a = b.actor_mut(i);
                *a.content_mut().get_or_default::<State>() = State::default();
                a.set_funnel_maximum(None);
            }
        });
    let i = owner;
    // Only the third skill's drones carry the slowing aura.
    if b.actors()[i].skill_definition().is_some_and(|k| k.id == S3) {
        b.hold_aura(i, move |b| hold_slow(b, i, c));
    }
    b.schedule_periodic(Cadence::delayed(WOLF_INTERVAL), Some(owner), move |b| {
        let now = b.time();
        let a = b.actor_mut(i);
        if !a.is_alive() || a.is_hidden() {
            return true;
        }
        let stage = ((now - a.deployed_at() + 1e-6) / c.stage_interval)
            .floor()
            .min(3.) as usize;
        let state = a.content_mut().get_or_default::<State>();
        if stage > state.wolf_stage {
            let first = state.wolf_stage == 0;
            state.wolf_stage = stage;
            if first && let Some(funnel) = a.funnel_profile() {
                a.set_funnel_maximum(Some(funnel.maximum * c.ramp_cap));
            }
        }
        true
    });
    let h = b.hooks_mut();
    h.on_skill_open.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Lappland>().copied() else {
            return;
        };
        let mut f = Formation::default();
        release(a, &mut f.drones, wave_size(b, i, c));
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<State>()
            .formation = Some(Rc::new(RefCell::new(f)));
    });
    h.on_skill_tick.for_unit(owner, |b, i, skill| {
        if let Some(c) = b.actors()[i].unit_config::<Lappland>().copied()
        {
            formation_tick(b, i, c, &skill.id);
        }
    });
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(state) = b.actor_mut(i).content_mut().get_mut::<State>() {
            state.formation = None;
        }
    });
}
