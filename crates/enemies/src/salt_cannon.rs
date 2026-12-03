use super::*;
use simcore_engine::engine::{AttackType, EnemyShotTarget};
use simcore_model::math::hypot;
use std::{cell::Cell, rc::Rc};

/// Eat selector: PhysicsRange CircleCollider2D m_Radius 1.0; PRTS 盐坨子炮 gives 1.1 with the enemy's own collider.
const BOARD_RADIUS: f64 = 1.1;
/// Eat AdvancedSelectorWithMassRange _condType 1, _massLevel 3 (skill text: 重量小于等于3).
const MAX_MASS: f64 = 3.;
/// Eat talent blackboard max_cnt 1.
const SEATS: usize = 1;
/// projectile_trap_cnnon_small(_death) ParacurveMovement _speed.
const SHOT_SPEED: f64 = 5.;
/// DurbusAbility _randomOffsetBound.
const RELEASE_HALF: f64 = 0.2;
/// _buffsToReleasedPassenger cnnon_projectile_arrive lifeTime, excluded by the Eat validator.
const REBOARD_AFTER: f64 = 0.1;
/// enemy_database enemy_10043_sailor MoveSpeedUp.move_speed / speed_up_duration (template sailor_t[move_speed_up]:
/// on cnnon_t[release], MOVE_SPEED FINAL_SCALER for speed_up_duration).
const SAILOR: (&str, f64, f64) = ("enemy_10043_sailor", 2., 1.);

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    landing: (i32, i32),
    route_end: (i32, i32),
    sp_cost: f64,
    init_sp: f64,
    sp_recovery: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let r = input.record;
    let pair = |v: &Value| (v[0].as_i64().unwrap_or(0) as i32, v[1].as_i64().unwrap_or(0) as i32);
    Params {
        landing: pair(&r["landing"]),
        route_end: pair(&r["routeEnd"]),
        sp_cost: num(r, "spCost", 6.),
        init_sp: num(r, "initSp", 0.),
        sp_recovery: num(r, "spRecovery", 1.),
    }
}

#[derive(Debug)]
struct Flight {
    shot: u64,
    passenger: Option<usize>,
}

#[derive(Debug, Default)]
struct Cannon {
    sp: f64,
    aboard: Option<usize>,
    flights: Vec<Flight>,
    /// cnnon_kill_mark: the death sequence has started.
    dying: bool,
}

/// cnnon_projectile_arrive on a released passenger.
#[derive(Debug)]
struct Arrived(f64);

const UNTARGETABLE: &str = "cnnon_t[target_free]";
/// cnnon_t[death] ON_BUFF_START: a UNIQUE buff under the override key "cripple" (重伤) keeps 矩 / 嵯峨's one out.
pub const CRIPPLE_GUARD: &str = "cripple1";

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(spawn),
    tick: Some(tick),
    death: Some(|b, i, _, _| release_aboard(b, i)),
    ..Hooks::EMPTY
};

fn spawn(b: &mut Battle, i: usize, ability: &EnemyAbility) {
    let Some(&p) = ability.config::<Params>() else { return };
    let actor = b.actor_mut(i);
    actor.content_mut().insert(Cannon { sp: p.init_sp.max(0.), ..Cannon::default() });
    let mut fixed = Buff::new("cnnon:fixed", Value::Null);
    // cnnon_t[death] abnormalFlags [6] UNDEADABLE: the engine keeps every non-forced HP change at 1 or above.
    fixed.flags = json!({"noMove": true, "unblockable": true, "noDisplace": true, "undeadable": true});
    fixed.persist = true;
    actor.put(fixed);
    let mut guard = Buff::new(CRIPPLE_GUARD, Value::Null);
    guard.persist = true;
    actor.put(guard);
    install_status_rejection(b, i, 100, |_, status| status == Status::Cold);
    b.hooks_mut().on_hp_damage.on_owned(i, -1000, false, |b, target, _, hp| {
        if b.hook_owner() != Some(target) || !(hp.amount > 0.) {
            return;
        }
        let current = b.actors()[target].hp();
        if current <= 1. + 1e-9 {
            hp.amount = 0.;
            death_branch(b, target);
        } else {
            hp.amount = hp.amount.min(current - 1.);
        }
    });
    // A direct HP loss (lose_hp, no damage event) is floored at 1 by the engine's UNDEADABLE and never runs the death
    // branch: the execution lives on ON_TAKE_DAMAGE only.
}

fn state(b: &mut Battle, i: usize) -> &mut Cannon {
    b.actor_mut(i).content_mut().get_or_default::<Cannon>()
}

/// cnnon_t[death] at the floor: no passenger => InstantKill from its own buff (no operator credit); with one =>
/// TARGET_FREE, the death sequence and the extra shot. Runs once.
fn death_branch(b: &mut Battle, i: usize) {
    if state(b, i).dying || !b.actors()[i].is_alive() {
        return;
    }
    let cannon = state(b, i);
    let carrying = cannon.aboard.is_some() || cannon.flights.iter().any(|f| f.passenger.is_some());
    if !carrying {
        // cnnon_t[death] fail branch: InstantKill on the buff owner.
        b.kill_wave_actor(i, None);
        return;
    }
    state(b, i).dying = true;
    let actor = b.actor_mut(i);
    let mut free = Buff::new(UNTARGETABLE, Value::Null);
    free.flags = json!({"untargetable": true});
    free.persist = true;
    actor.put(free);
    fire(b, i);
}

fn tick(b: &mut Battle, i: usize, ability: &EnemyAbility) {
    let Some(&p) = ability.config::<Params>() else { return };
    check_removed_shots(b, i);
    if !b.actors()[i].is_alive() {
        return;
    }
    if let Some(passenger) = state(b, i).aboard
        && !b.carry_enemy(i, passenger)
    {
        state(b, i).aboard = None;
    }
    let cannon = &b.actors()[i];
    let dying = cannon.content().get::<Cannon>().is_some_and(|c| c.dying);
    let stunned = cannon.flag(Flag::Stun);
    if !dying {
        board(b, i);
        let full = {
            let cannon = state(b, i);
            cannon.sp = (cannon.sp + p.sp_recovery * DT).min(p.sp_cost);
            cannon.sp + 1e-9 >= p.sp_cost
        };
        if full && !stunned {
            state(b, i).sp = 0.;
            fire(b, i);
        }
    }
}

fn board(b: &mut Battle, i: usize) {
    let cannon = b.actors()[i].content().get::<Cannon>();
    let seated = cannon.map_or(0, |c| {
        usize::from(c.aboard.is_some()) + c.flights.iter().filter(|f| f.passenger.is_some()).count()
    });
    if seated >= SEATS {
        return;
    }
    let (x, y) = b.actors()[i].position();
    let now = b.time();
    let mut best: Option<(f64, usize)> = None;
    for j in 0..b.actors().len() {
        let e = &b.actors()[j];
        if j == i
            || !e.is_enemy()
            || !e.is_alive()
            || e.is_hidden()
            || e.is_flying()
            || b.is_fixed_device_enemy(j)
            || e.mass() > MAX_MASS + 1e-9
            || e.content().get::<Arrived>().is_some_and(|a| now < a.0 - 1e-9)
        {
            continue;
        }
        let (ex, ey) = e.position();
        if hypot(ex - x, ey - y) > BOARD_RADIUS + 1e-9 {
            continue;
        }
        let taunt = e.s.taunt;
        if best.is_none_or(|(t, _)| taunt > t) {
            best = Some((taunt, j));
        }
    }
    if let Some((_, j)) = best
        && b.carry_enemy(i, j)
    {
        state(b, i).aboard = Some(j);
    }
}

fn fire(b: &mut Battle, i: usize) {
    let Some(&p) = b.actors()[i].enemy_ability().and_then(|a| a.config::<Params>()) else { return };
    let atk = b.actors()[i].attack();
    let passenger = state(b, i).aboard.take();
    let (lr, lc) = p.landing;
    let id = Rc::new(Cell::new(0));
    let own = Rc::clone(&id);
    let shot = b.enemy_projectile(
        i,
        EnemyShotTarget::Point(f64::from(lc), f64::from(lr)),
        SHOT_SPEED,
        true,
        move |b, _, x, y| land(b, i, own.get(), atk, (x, y)),
    );
    id.set(shot);
    state(b, i).flights.push(Flight { shot, passenger });
}

fn take_flight(b: &mut Battle, i: usize, shot: u64) -> Option<Flight> {
    let flights = &mut state(b, i).flights;
    let at = flights.iter().position(|f| f.shot == shot)?;
    Some(flights.remove(at))
}

fn land(b: &mut Battle, i: usize, shot: u64, atk: f64, (x, y): (f64, f64)) {
    let flight = take_flight(b, i, shot);
    let (row, col) = (y.round() as i32, x.round() as i32);
    let targets: Vec<usize> = (0..b.actors().len())
        .filter(|&j| {
            let a = &b.actors()[j];
            let (ty, tx) = (a.position().1.round() as i32, a.position().0.round() as i32);
            // HitBehaviour: opponents, any motion, normal units (not devices), camouflage ignored, target-free excluded.
            !a.is_enemy()
                && a.is_alive()
                && !a.is_hidden()
                && !a.is_device()
                && !a.flag(Flag::Untargetable)
                && !a.flag(Flag::Invulnerable)
                && !a.flag(Flag::Sleep)
                && (ty - row).abs() <= 1
                && (tx - col).abs() <= 1
        })
        .collect();
    for j in targets {
        let mut d = DamageEvent::new(Some(i), DamageType::Phys, atk);
        d.attack_type = AttackType::Normal;
        d.is_skill = true;
        d.tags = vec!["enemyAbility", "saltCannon"];
        b.deal_damage(j, d);
    }
    if let Some(passenger) = flight.and_then(|f| f.passenger) {
        release(b, i, passenger, (x, y));
    }
    if state(b, i).dying && b.actors()[i].is_alive() {
        b.kill_wave_actor(i, None);
    }
}

/// A shot that left the field without landing (removed by a projectile-clearing effect).
fn check_removed_shots(b: &mut Battle, i: usize) {
    let gone: Vec<u64> = state(b, i)
        .flights
        .iter()
        .map(|f| f.shot)
        .collect::<Vec<_>>()
        .into_iter()
        .filter(|&shot| b.enemy_projectile_position(shot).is_none())
        .collect();
    for shot in gone {
        let Some(flight) = take_flight(b, i, shot) else { continue };
        if let Some(passenger) = flight.passenger
            && b.actors()[passenger].is_alive()
        {
            b.kill_wave_actor(passenger, None);
        }
        if state(b, i).dying && b.actors()[i].is_alive() {
            b.kill_wave_actor(i, None);
        }
    }
}

fn release(b: &mut Battle, i: usize, passenger: usize, (x, y): (f64, f64)) {
    let Some(&p) = b.actors()[i].enemy_ability().and_then(|a| a.config::<Params>()) else { return };
    if !b.actors()[passenger].is_alive() {
        return;
    }
    let dx = -RELEASE_HALF + 2. * RELEASE_HALF * b.rng_draw();
    let dy = -RELEASE_HALF + 2. * RELEASE_HALF * b.rng_draw();
    b.unload_enemy_to(passenger, (x + dx, y + dy), p.route_end);
    let until = b.time() + REBOARD_AFTER;
    let actor = b.actor_mut(passenger);
    actor.content_mut().insert(Arrived(until));
    if actor.key() == SAILOR.0 {
        let mut speed = Buff::new("sailor_t[speed_up]", json!({"moveMul": SAILOR.1}));
        speed.left = SAILOR.2;
        actor.put(speed);
    }
}

fn release_aboard(b: &mut Battle, i: usize) {
    let mut passengers: Vec<usize> = state(b, i).aboard.take().into_iter().collect();
    for flight in &mut state(b, i).flights {
        passengers.extend(flight.passenger.take());
    }
    let at = b.actors()[i].position();
    for passenger in passengers {
        release(b, i, passenger, at);
    }
}
