use super::helpers::{elem, hurt};
use super::*;
use simcore_model::{grid::Tile, math::hypot};

const SHIELD: &str = "reg:shield";
const DISCHARGE_CAST: f64 = 88. / 30.;
const DISCHARGE_EVENT: f64 = 73. / 30.;
/// ShieldGen plays a 1.666667 s animation that attack speed can shorten but never lengthen; the shield goes
/// up 0.866667 s in.
const SHIELD_GEN: &str = "ShieldGen";
const SHIELD_GEN_CLIP: f64 = 50. / 30.;
const SHIELD_GEN_EVENT: f64 = 26. / 30.;
/// Seconds between checks for being blocked, the first after one interval.
const SHIELD_LISTENER: f64 = 0.1;

#[derive(Clone, Debug)]
pub(super) struct Params {
    ratio: f64,
    chained: f64,
    chain_targets: f64,
    chain_per: f64,
    chain_extra: f64,
    chain_range: f64,
    charge_cap: f64,
    charge_bonus: f64,
    power_resets: bool,
    resistance: f64,
    boosted: f64,
    discharge_initial: f64,
    discharge_period: f64,
    discharge_radius: f64,
    discharge_scale: f64,
    discharge_element: f64,
    weather_period: f64,
    weather_scale: f64,
    weather_element: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let talent = |key, default| input.talent_or(key, default);
    let shield = &input.skill("ShieldGen")["bb"];
    let discharge = input.skill("Discharge");
    let board = &discharge["bb"];
    let ratio = talent("Passive.attack@ep_damage_ratio", 0.4);
    let period = num(discharge, "cooldown", 0.);
    let sp = num(discharge, "spCost", 0.);
    let (initial, period) = if period > 0. {
        (num(discharge, "initCooldown", 0.), period)
    } else if sp > 0. {
        (sp, sp)
    } else {
        (f64::INFINITY, f64::INFINITY)
    };
    Params {
        ratio,
        chained: talent("Charge.attack@chain.atk_scale", 0.),
        chain_targets: talent("Charge.attack@chain.max_target", 2.),
        chain_per: talent("Charge.attack@selector.stack_per_extra", 1.).max(1.),
        chain_extra: talent("Charge.attack@selector.extra_per_stack", 1.),
        chain_range: talent("Passive.attack@projectile_range", 1.5),
        charge_cap: talent("Charge.max_stack_cnt", 5.),
        charge_bonus: talent("Charge.atk", 0.2),
        power_resets: input.key != "enemy_9037_aceel_2",
        resistance: (1. - num(shield, "damage_resistance", 0.4)).max(0.),
        boosted: num(shield, "damage_scale", 1.5),
        discharge_initial: initial,
        discharge_period: period,
        discharge_radius: num(board, "range_radius", 1.5),
        discharge_scale: num(board, "atk_scale", 1.25),
        discharge_element: num(board, "ep_damage_ratio", ratio),
        weather_period: talent("Weather.interval", 0.),
        weather_scale: talent("Weather.atk_scale", 1.),
        weather_element: talent("Weather.ep_damage_ratio", 0.4),
    }
}

#[derive(Debug)]
struct State {
    boost: bool,
    charge: Option<(usize, u32, f64)>,
    jump: Option<(usize, f64)>,
    weather: Beat,
    discharge: f64,
    /// A Discharge cast in progress.
    cast: Option<DischargeCast>,
    listener: Beat,
    power: Option<f64>,
    spawn_col: i32,
}

/// A Discharge cast: seconds since it began, when it strikes and when it ends (fixed as it began), and
/// whether it began blocked.
#[derive(Debug)]
struct DischargeCast {
    elapsed: f64,
    event: f64,
    end: f64,
    combat: bool,
    /// The units in reach when Discharge began. Targets are chosen at the start, and the hit strikes these.
    targets: Vec<usize>,
}

/// The thunder strikes this long after it is called.
const THUNDER_DELAY: f64 = 0.15;

fn on_cross((r, c): Tile, (y, x): Tile, reach: i32) -> bool {
    (r == y && (c - x).abs() <= reach) || (c == x && (r - y).abs() <= reach)
}

/// The thunder's mark: of the tiles a unit stands on that can be built on and flown over, the one with the most
/// operators on it and beside it, the first in rows and then columns among equals. The thunder then strikes everyone
/// within two tiles along its row and column.
fn call_thunder(b: &mut Battle, i: usize, p: &Params, col: i32, side: i32) {
    let field = b.battlefield();
    let units = || b.actors().iter().filter(|u| u.is_alive() && u.is_default_ally() && !u.is_hidden());
    let mut stands: Vec<_> = units()
        .filter(|u| !u.enemy_class_ally())
        .map(Actor::tile)
        .filter(|&t| (side == 0 || (t.1 - col).signum() == side) && field.buildable(t) && field.fly_passable(t))
        .collect();
    stands.sort_unstable();
    let mut best = None;
    let mut most = 0;
    for tile in stands {
        let n = units().filter(|u| u.is_operator() && on_cross(tile, u.tile(), 1)).count();
        if n > most {
            most = n;
            best = Some(tile);
        }
    }
    let Some(best) = best else { return };
    let (scale, element) = (p.weather_scale, p.weather_element);
    b.after_effect(THUNDER_DELAY, false, move |b| {
        for j in 0..b.actors().len() {
            if b.enemy_area_selectable(i, j) && on_cross(best, b.actors()[j].tile(), 2) {
                arts_and_neural(b, i, j, scale, element, DamagePath::Ranged);
            }
        }
    });
}

fn arts_and_neural(b: &mut Battle, i: usize, j: usize, scale: f64, ratio: f64, path: DamagePath) {
    hurt(
        b,
        Some(i),
        j,
        b.actors()[i].attack() * scale,
        DamageType::Arts,
        path,
        AttackType::Normal,
    );
    elem(b, i, j, b.actors()[i].attack() * ratio, "neural");
}

/// aceel[shield] goes on. If the eel is already blocked, it breaks at once into aceel[power-atk], as it
/// does when the eel is blocked later.
fn shield(a: &mut Actor, resistance: f64) {
    let mut shield = Buff::new(SHIELD, json!({"physTakenMul": resistance, "artsTakenMul": resistance}));
    shield.persist = true;
    a.put(shield);
    break_shield(a);
}

fn break_shield(a: &mut Actor) {
    if a.blocker().is_some() && a.buffs().iter().any(|buff| buff.key == SHIELD) {
        a.remove(SHIELD);
        if let Some(s) = a.content_mut().get_mut::<State>() {
            s.boost = true;
        }
    }
}

/// Every 0.1 s, an eel that has no shield, is not blocked and is out of combat casts ShieldGen, interrupting
/// its current ability. It counts as in combat while blocked and, after that, until the ability it began there
/// ends. ShieldGen ignores silence, has no cooldown and does not wait for the basic attack, but the eel must be
/// able to act. It stands still for the cast, and the shield goes up partway through.
fn shield_gen(b: &mut Battle, i: usize, p: &Params) {
    let dt = b.dt();
    let now = b.time();
    let a = b.actor_mut(i);
    tick_skill(a, SHIELD_GEN, 0.);
    let Some(s) = a.content_mut().get_mut::<State>() else {
        return;
    };
    if !s.listener.advance(dt, Cadence::delayed(SHIELD_LISTENER)) {
        return;
    }
    let discharge_in_combat = s.cast.as_ref().is_some_and(|cast| cast.combat);
    let shielded = a.buffs().iter().any(|buff| buff.key == SHIELD);
    let in_combat = a.blocker().is_some() || a.in_attack_state(now) || discharge_in_combat;
    if shielded || in_combat || !a.can_cast_enemy_skill(now, false) || !skill_ready(a, SHIELD_GEN) {
        return;
    }
    interrupt_casts(a);
    let cast = Cast::AttackSpeed { clip: SHIELD_GEN_CLIP, max_scale: Some(1.) };
    begin_skill(a, SHIELD_GEN, 0., cast.seconds(a));
    let (at, resistance) = (cast.at(a, SHIELD_GEN_EVENT), p.resistance);
    on_skill_event(b, i, SHIELD_GEN, at, move |b| shield(b.actor_mut(i), resistance));
}

fn tick(b: &mut Battle, i: usize, p: &Params) {
    let dt = b.dt();
    break_shield(b.actor_mut(i));
    shield_gen(b, i, p);
    let a = b.actor_mut(i);
    let Some(s) = a.content_mut().get_mut::<State>() else {
        return;
    };
    if p.weather_period > 0. && s.weather.advance(dt, Cadence::delayed(p.weather_period)) {
        let col = s.spawn_col;
        let side = b.actors()[i]
            .route_destination()
            .map_or(0, |(_, end)| (end - col).signum());
        call_thunder(b, i, p, col, side);
    }

    // Discharge takes the place of a basic attack that is due, if at least one target is inside its circle.
    // The boosted attack has higher priority, so one that is due on a blocker goes first. The slowdown in force at
    // the start fixes both the cast's length and its hit time. The cooldown stands still during the cast and
    // restarts when it ends, and so does the basic attack's interval. The idle cooldown also runs at the slowed rate.
    let now = b.time();
    let (can_continue, can_start, rate, attack_due, blocked, shield_gen) = {
        let a = &b.actors()[i];
        // ShieldGen's trigger interrupts the current ability; no Discharge starts under its cast.
        let shield_gen = skill_casting(a, SHIELD_GEN);
        (
            a.can_cast_enemy_skill(now, false) && !a.flag(Flag::Unbalanced) && !shield_gen,
            can_cast_skill(a, now, "Discharge") && !shield_gen,
            slow_down(a),
            a.attack_due(now),
            a.blocker().is_some(),
            shield_gen,
        )
    };
    let (x, y) = b.actors()[i].position();
    let in_reach = |b: &Battle| -> Vec<usize> {
        (0..b.actors().len())
            .filter(|&j| {
                b.enemy_area_selectable(i, j) && b.actors()[j].overlaps_circle(x, y, p.discharge_radius)
            })
            .collect()
    };
    let reach = in_reach(b);
    let any_target = !reach.is_empty();
    let frame = b.frame();
    let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>() else {
        return;
    };
    let mut fire = None;
    let mut restart = false;
    let mut interrupted = false;
    let mut hold = None;
    if let Some(cast) = s.cast.as_mut() {
        let before = cast.elapsed;
        cast.elapsed += dt;
        if can_continue && before < cast.event - 1e-6 && cast.elapsed >= cast.event - 1e-6 {
            fire = Some(cast.targets.clone());
        }
        if !can_continue || cast.elapsed >= cast.end - 1e-6 {
            s.cast = None;
            s.discharge = p.discharge_period;
            restart = true;
            interrupted = !can_continue;
        }
    } else {
        // The interval to the next basic attack starts when the boosted attack's animation ends.
        if let Some(left) = s.power.as_mut() {
            *left -= dt * rate;
            if *left <= 1e-9 {
                s.power = None;
                restart = p.power_resets;
            }
        }
        s.discharge -= dt * rate;
        if can_continue && can_start && s.discharge <= 1e-9 && attack_due
            && !(s.boost && blocked) && s.power.is_none() && any_target
        {
            let end = DISCHARGE_CAST / rate;
            s.cast = Some(DischargeCast {
                elapsed: 0.,
                event: event_delay(frame, DISCHARGE_EVENT, 1. / rate),
                end,
                combat: blocked,
                targets: reach,
            });
            hold = Some(end);
        }
    }
    if let Some(targets) = fire {
        for j in targets {
            if b.actors()[j].is_alive() && !b.actors()[j].is_hidden() {
                arts_and_neural(b, i, j, p.discharge_scale, p.discharge_element, DamagePath::Melee);
            }
        }
    }
    let a = b.actor_mut(i);
    if restart {
        // The next basic attack begins one full interval later and lands its wind-up after that.
        a.restart_attack(true);
    }
    if let Some(end) = hold {
        // The leader stands for the cast; no basic attack begins meanwhile (see `attack_profile`).
        a.hold_turns(cast_turns(a.frame(), end));
    }
    if interrupted && !shield_gen {
        a.set_held_turns(0);
    }
}

fn dealt(b: &mut Battle, i: usize, target: usize, p: &Params) {
    // Each attack that deals damage adds a stack on its target, up to five.
    // Switching targets drops the old target's stacks.
    let deployment = b.actors()[target].deployment();
    if p.chained > 0.
        && let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>()
    {
        let before = s
            .charge
            .filter(|&(t, d, _)| (t, d) == (target, deployment))
            .map_or(0., |(_, _, n)| n);
        s.charge = Some((target, deployment, (before + 1.).min(p.charge_cap)));
    }
    let jump = b
        .actor_mut(i)
        .content_mut()
        .get_mut::<State>()
        .and_then(|s| {
            s.jump
                .filter(|(j, _)| *j == target)
                .and_then(|_| s.jump.take())
        });
    if let Some((_, stacks)) = jump {
        let limit = p.chain_targets - 1. + (stacks / p.chain_per).floor() * p.chain_extra;
        let charge = 1. + stacks * p.charge_bonus;
        let mut from = target;
        let mut seen = vec![target];
        let mut decay = 1.;
        for _ in 0..(limit.ceil() as usize).min(8) {
            let (x, y) = b.actors()[from].position();
            let mut nearest = None;
            let mut distance = f64::INFINITY;
            for j in 0..b.actors().len() {
                if !b.enemy_area_selectable(i, j)
                    || seen.contains(&j)
                    || !b.actors()[j].overlaps_circle(x, y, p.chain_range)
                {
                    continue;
                }
                let (tx, ty) = b.actors()[j].position();
                let d = hypot(tx - x, ty - y);
                if nearest.is_none() || d < distance - 1e-9 {
                    nearest = Some(j);
                    distance = d;
                }
            }
            let Some(j) = nearest else { break };
            decay *= p.chained;
            hurt(
                b,
                Some(i),
                j,
                b.actors()[i].attack() * decay * charge,
                DamageType::Arts,
                DamagePath::Ranged,
                AttackType::Normal,
            );
            elem(b, i, j, b.actors()[i].attack() * p.ratio * decay, "neural");
            from = j;
            seen.push(j);
        }
    }
    elem(b, i, target, b.actors()[i].attack() * p.ratio, "neural");
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let a = b.actor_mut(i);
        let col = a.tile().1;
        a.content_mut().insert(State {
            boost: false,
            charge: None,
            jump: None,
            weather: Beat::default(),
            discharge: p.discharge_initial,
            cast: None,
            listener: Beat::default(),
            power: None,
            spawn_col: col,
        });
    }),
    tick_hidden: true,
    attack_profile: Some(|a, _| EnemyAttackProfile {
        // No basic attack begins while the Discharge cast runs.
        suppress: a.content().get::<State>().is_some_and(|s| s.cast.is_some()),
        ..Default::default()
    }),
    tick: Some(|b, i, ability| {
        if let Some(p) = ability.config::<Params>() {
            tick(b, i, p);
        }
    }),
    hit_out: Some(|b, i, j, ability, event| {
        let rest = {
            let a = &b.actors()[i];
            a.attack_swing()
                .map_or(0., |(_, rest)| rest)
        };
        let deployment = b.actors()[j].deployment();
        if event.is_attack()
            && let Some(p) = ability.config::<Params>()
            && let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>()
        {
            if std::mem::take(&mut s.boost) {
                event.multiplier *= p.boosted;
                s.power = Some(rest);
            }
            if p.chained > 0. {
                // Scale the attack before mitigation using the stacks
                // already on its main target. The first hit gets no
                // bonus because it adds its own stack only after damage.
                let stacks = s.charge.filter(|&(t, d, _)| (t, d) == (j, deployment)).map_or(0., |(_, _, n)| n);
                event.amount *= 1. + stacks * p.charge_bonus;
                s.jump = Some((j, stacks));
            }
        }
    }),
    dealt: Some(|b, i, j, ability, _, _| {
        if let Some(p) = ability.config::<Params>() {
            dealt(b, i, j, p);
        }
    }),
    ..Hooks::EMPTY
};
