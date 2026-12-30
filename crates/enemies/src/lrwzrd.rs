// The wizard collects soul vortices within a quarter tile, up to three stacks. Holding a stack, it
// aims first at its blocker, otherwise at the highest-priority ally in its row or column, flying units
// included. The beam runs 15 tiles in one cardinal direction, is 0.65 tiles wide and hits each target
// once per second. While it is active the wizard gains ATK every second, up to a cap set by the stacks
// held as the cast starts.
//
// The cast takes the main attack's turn and lasts 8 s whatever the attack speed or slow; the wizard
// stands still for it. A stun, freeze, levitation, sleep, push, pull or death interrupts it, and the
// 15 s cooldown restarts when the cast ends either way.
// - The beam appears after a 0.2 s pre-delay, which is also when the stacks are spent. A cast
//   interrupted before that neither fires nor spends them.
// - The beam and the ATK bonus both end with the cast, finished or interrupted.
use super::channel::casting;
use super::*;

const SOUL: &str = "enemy_1428_lrsoul"; // Soul vortex.
const SOUL_CAP: u32 = 3; // Vortices can be collected until three stacks are held.
const PICKUP: f64 = 0.25; // Soul pickup radius, before the vortex's own trigger radius is added.
const CAST_SECONDS: f64 = 8.; // Fixed length of the cast.
const PRE_DELAY: f64 = 0.2; // Delay before the beam appears.
const BEAM_WIDTH: f64 = 0.65; // Width of the beam in tiles.
const BEAM_LENGTH: f64 = 15.; // Distance the beam reaches.
const REHIT: f64 = 1.; // Minimum time between hits on the same target.
const BOOST_STEP: f64 = 1.; // Interval between attack bonus updates.
const BOOST: &str = "lrwzrd:boost";

#[derive(Clone, Debug)]
pub(super) struct Params {
    cooldown: f64,
    initial: f64,
    ladder: f64,
    scale: f64,
    step: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let laser = input.skill("Laser");
    Params {
        cooldown: num(laser, "cooldown", 15.),
        initial: num(laser, "initCooldown", 0.),
        ladder: num(&laser["bb"], "atk_ladder", 0.25),
        scale: num(&laser["bb"], "atk_scale", 0.4),
        step: num(&laser["bb"], "atk_step", 0.4),
    }
}

#[derive(Debug)]
struct Beam {
    /// The Laser cast the beam belongs to.
    serial: u64,
    elapsed: f64,
    /// The beam is out, after the pre-delay.
    shining: bool,
    cap: f64,
    origin: (f64, f64),
    dir: (f64, f64),
    hit: Vec<(simcore_engine::engine::Deployment, f64)>,
}

#[derive(Debug, Default)]
struct Souls {
    stacks: u32,
    beam: Option<Beam>,
}

// Prefer the blocker. Otherwise, among allies on the same row or column,
// prefer higher taunt and then the most recently deployed.
fn laser_target(battle: &Battle, enemy: usize) -> Option<usize> {
    let (r, c) = battle.actors()[enemy].tile();
    let mut list: Vec<usize> = (0..battle.actors().len())
        .filter(|&j| {
            let (tr, tc) = battle.actors()[j].tile();
            (tr == r || tc == c) && battle.enemy_can_target(enemy, j, true)
        })
        .collect();
    if let Some(blocker) = battle.actors()[enemy].blocker() {
        if battle.actors()[blocker].is_alive() {
            return Some(blocker);
        }
    }
    battle.sort_enemy_attack_targets(enemy, &mut list);
    list.first().copied()
}

fn in_beam(battle: &Battle, enemy: usize, j: usize, beam: &Beam) -> bool {
    let (x, y) = beam.origin;
    let (ux, uy) = battle.actors()[j].position();
    let (dx, dy) = beam.dir;
    let along = (ux - x) * dx + (uy - y) * dy;
    let off = ((ux - x) * dy - (uy - y) * dx).abs();
    (0. ..=BEAM_LENGTH).contains(&along)
        && off <= BEAM_WIDTH / 2.
        && battle.enemy_area_selectable(enemy, j)
}

fn beam_step(battle: &mut Battle, enemy: usize, p: &Params) {
    let dt = battle.dt();
    let now = battle.time();
    let actor = battle.actor_mut(enemy);
    let state = actor.content_mut().get_or_default::<Souls>();
    let Some(mut beam) = state.beam.take() else {
        return;
    };
    // The cast ended, run out or interrupted: the beam and the attack bonus go with it (the skill timer has already
    // ended the cast this tick).
    if !casting(actor, "Laser", beam.serial) {
        actor.remove(BOOST);
        return;
    }
    beam.elapsed += dt;
    // The beam appears 0.2 seconds into the cast. It cannot
    // deal damage or grant its attack bonus before then.
    if beam.elapsed < PRE_DELAY - 1e-9 {
        actor.content_mut().get_or_default::<Souls>().beam = Some(beam);
        return;
    }
    if !beam.shining {
        // As the beam comes out the held vortices are spent.
        beam.shining = true;
        actor.content_mut().get_or_default::<Souls>().stacks = 0;
    }
    let boost = beam
        .cap
        .min(p.step * ((beam.elapsed + 1e-9) / BOOST_STEP).floor());
    // Add the vortex ATK bonus to other percentage
    // ATK bonuses before calculating the attack.
    let mut atk_boost = Buff::new(BOOST, json!({"atkPct": boost}));
    atk_boost.persist = true;
    battle.actor_mut(enemy).put(atk_boost);
    let amount = battle.actors()[enemy].attack() * p.scale;
    let targets: Vec<usize> = (0..battle.actors().len())
        .filter(|&j| in_beam(battle, enemy, j, &beam))
        .collect();
    beam.hit.retain(|&(_, at)| now - at < REHIT - 1e-9);
    for j in targets {
        let target = battle.deployed_ref(j);
        if beam.hit.iter().any(|&(k, _)| k == target) {
            continue;
        }
        beam.hit.push((target, now));
        helpers::ranged_hit(battle, enemy, j, amount, DamageType::Arts, &["laser"]);
    }
    battle
        .actor_mut(enemy)
        .content_mut()
        .get_or_default::<Souls>()
        .beam = Some(beam);
}

fn tick(battle: &mut Battle, enemy: usize, ability: &EnemyAbility) {
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    tick_skill(battle.actor_mut(enemy), "Laser", p.initial);
    // Collect vortices touching the aura even during the cast. Those collected
    // after the beam comes out stay for the next cast.
    let (x, y) = battle.actors()[enemy].position();
    let hidden = battle.actors()[enemy].is_hidden();
    for j in 0..battle.actors().len() {
        let stacks = battle.actors()[enemy]
            .content()
            .get::<Souls>()
            .map_or(0, |s| s.stacks);
        if hidden || stacks >= SOUL_CAP {
            break;
        }
        let other = &battle.actors()[j];
        // Only vortices on the ground can be collected.
        if j != enemy
            && other.key() == SOUL
            && other.is_alive()
            && !other.is_flying()
            && other.overlaps_circle(x, y, PICKUP)
        {
            battle
                .actor_mut(enemy)
                .content_mut()
                .get_or_default::<Souls>()
                .stacks += 1;
            // Collecting a vortex triggers its
            // ordinary death effects without
            // awarding a kill to an operator.
            battle.kill_wave_actor(j, None);
        }
    }
    beam_step(battle, enemy, p);
}

/// The laser replaces an attack. It needs a target in line and at least one soul held.
fn attack_turn(battle: &mut Battle, enemy: usize, ability: &EnemyAbility, _own_only: bool) -> Option<f64> {
    let dt = battle.dt();
    let p = ability.config::<Params>()?;
    let actor = &battle.actors()[enemy];
    let stacks = actor.content().get::<Souls>().map_or(0, |s| s.stacks);
    if stacks == 0
        || skill_timer(actor, "Laser").is_none_or(|left| left > 1e-9)
        || !can_cast_skill(actor, battle.time(), "Laser")
    {
        return None;
    }
    let target = laser_target(battle, enemy)?;
    let (x, y) = battle.actors()[enemy].position();
    let (tx, ty) = battle.actors()[target].position();
    let (dx, dy) = (tx - x, ty - y);
    let dir = if dx.abs() >= dy.abs() {
        (if dx < 0. { -1. } else { 1. }, 0.)
    } else {
        (0., if dy < 0. { -1. } else { 1. })
    };
    let actor = battle.actor_mut(enemy);
    let cast = Cast::Specified(CAST_SECONDS).seconds(actor);
    begin_skill(actor, "Laser", p.cooldown, cast);
    let serial = cast_serial(actor, "Laser");
    // The tick that follows this turn is the cast's first frame.
    actor.content_mut().get_or_default::<Souls>().beam = Some(Beam {
        serial,
        elapsed: -dt,
        shining: false,
        cap: (p.ladder * f64::from(stacks)).abs(),
        origin: (x, y),
        dir,
        hit: Vec::new(),
    });
    Some(cast)
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    attack_turn: Some(attack_turn),
    ..Hooks::EMPTY
};
