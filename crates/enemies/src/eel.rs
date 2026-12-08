use super::helpers::{elem, hurt};
use super::*;
use simcore_engine::engine::stage::{COLS, ROWS};
use simcore_model::{grid::Tile, math::hypot};

const SHIELD: &str = "reg:shield";
const MIRROR_BRANCH: &str = "boss_battle_multi_player";
/// Discharge cast duration and damage event timing (seconds).
const DISCHARGE_CAST: f64 = 2.933333;
const DISCHARGE_EVENT: f64 = 2.433333;

#[derive(Debug)]
pub(super) struct Params {
    ratio: f64,
    chained: f64,
    chain_targets: f64,
    chain_per: f64,
    chain_extra: f64,
    chain_range: f64,
    charge_cap: f64,
    charge_bonus: f64,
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
    /// aceel[atk-stack] on the current target: (target, valid stacks).
    charge: Option<(usize, f64)>,
    jump: Option<(usize, f64)>,
    weather: f64,
    discharge: f64,
    /// A Discharge cast in progress: clip time played so far, whether its event has gone off.
    cast: Option<super::helpers::AttackClip>,
    /// Remaining cast time of the boosted attack after its hit.
    power: Option<f64>,
    spawn_col: i32,
}

/// Effective animation/cooldown rate under the strongest active slowdown debuff (clamped to 0.03..=4.0).
fn slow_down(a: &Actor) -> f64 {
    a.buffs()
        .iter()
        .filter(|buff| buff.key == "slowdown")
        .filter_map(|buff| buff.mods().get("aspdPct").and_then(|v| v.as_f64()))
        .fold(1_f64, |rate, pct| rate.min(1. + pct))
        .clamp(0.03, 4.)
}

fn on_cross((r, c): Tile, (y, x): Tile) -> bool {
    (r == y && (c - x).abs() <= 2) || (c == x && (r - y).abs() <= 2)
}

fn strike_crowd(b: &mut Battle, i: usize, p: &Params, col: i32, side: i32) {
    let units: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, u)| u.alive && !u.is_enemy() && !u.device && !u.hidden)
        .map(|(j, u)| (j, u.tile()))
        .collect();
    let mut best = None;
    let mut most = 0;
    for r in 0..ROWS {
        for c in 0..COLS {
            if side != 0 && (c - col).signum() != side {
                continue;
            }
            let n = units
                .iter()
                .filter(|(_, tile)| on_cross((r, c), *tile))
                .count();
            if n > most {
                most = n;
                best = Some((r, c));
            }
        }
    }
    let Some(best) = best else { return };
    for (j, tile) in units {
        if on_cross(best, tile) && b.enemy_area_selectable(i, j) {
            arts_and_neural(b, i, j, p.weather_scale, p.weather_element);
        }
    }
}

fn arts_and_neural(b: &mut Battle, i: usize, j: usize, scale: f64, ratio: f64) {
    hurt(
        b,
        Some(i),
        j,
        b.actors()[i].attack() * scale,
        DamageType::Arts,
    );
    elem(b, i, j, b.actors()[i].attack() * ratio, "neural");
}

fn tick(b: &mut Battle, i: usize, p: &Params) {
    let a = b.actor_mut(i);
    let shielded = a.buffs().iter().any(|buff| buff.key == SHIELD);
    if a.blocker().is_some() {
        if shielded {
            a.remove(SHIELD);
            if let Some(s) = a.content_mut().get_mut::<State>() {
                s.boost = true;
            }
        }
    } else if !shielded {
        let mut shield = Buff::new(
            SHIELD,
            json!({"physTakenMul": p.resistance, "artsTakenMul": p.resistance}),
        );
        shield.persist = true;
        a.put(shield);
    }
    let Some(s) = a.content_mut().get_mut::<State>() else {
        return;
    };
    s.weather += DT;
    let strike = p.weather_period > 0. && s.weather + 1e-9 >= p.weather_period;
    if strike {
        s.weather = 0.;
        let col = s.spawn_col;
        let side = b.actors()[i]
            .route_destination()
            .map_or(0, |(_, end)| (end - col).signum());
        strike_crowd(b, i, p, col, side);
    }

    // Discharge casts in place of a basic attack once off cooldown and at least one target is inside the circle
    // (a due boosted attack on a blocker takes priority). Both the cast and idle cooldown scale with slow_down,
    // and the basic attack interval restarts when the cast ends.
    let now = b.time();
    let (can_continue, silenced, rate, cooldown, wind, interval, blocked) = {
        let a = &b.actors()[i];
        let swing = a
            .enemy_definition()
            .and_then(|d| d.attack_swing(a.interval()));
        let wind = if a.attack_cycle() {
            0.
        } else {
            swing.map_or(0., |(wind, _)| wind)
        };
        (
            a.can_cast_enemy_skill(now, false) && !a.flag(Flag::Unbalanced),
            a.flag(Flag::Silence),
            slow_down(a),
            a.attack_cooldown(),
            wind,
            a.interval(),
            a.blocker().is_some(),
        )
    };
    let attack_due = cooldown <= 1e-9 || (cooldown > wind + 1e-9 && cooldown - DT <= wind + 1e-9);
    let (x, y) = b.actors()[i].position();
    let in_reach = |b: &Battle| -> Vec<usize> {
        // Include the standard 0.25-tile target collision radius when checking circular reach.
        (0..b.actors().len())
            .filter(|&j| {
                b.enemy_area_selectable(i, j) && in_radius(b, j, x, y, p.discharge_radius + 0.25)
            })
            .collect()
    };
    let any_target = !in_reach(b).is_empty();
    let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>() else {
        return;
    };
    let mut fire = false;
    let mut restart = false;
    let mut hold = false;
    if let Some(clip) = s.cast.as_mut() {
        let (on_attack, ended) =
            clip.advance(DT * rate, can_continue, DISCHARGE_EVENT, DISCHARGE_CAST);
        fire = on_attack;
        if ended {
            s.cast = None;
            s.discharge = p.discharge_period;
            restart = true;
        } else {
            hold = true;
        }
    } else {
        // The boosted attack also restarts the next basic attack interval when its cast finishes.
        if let Some(left) = s.power.as_mut() {
            *left -= DT * rate;
            if *left <= 1e-9 {
                s.power = None;
                restart = true;
            }
        }
        s.discharge -= DT * rate;
        if can_continue
            && !silenced
            && s.discharge <= 1e-9
            && attack_due
            && !(s.boost && blocked)
            && s.power.is_none()
            && any_target
        {
            s.cast = Some(Default::default());
            hold = true;
        }
    }
    if fire {
        for j in in_reach(b) {
            arts_and_neural(b, i, j, p.discharge_scale, p.discharge_element);
        }
    }
    let a = b.actor_mut(i);
    if restart {
        // The next basic attack begins one full interval later and lands its wind-up after that.
        a.set_attack_timing(interval + wind, None);
    } else if hold {
        // The leader stands for the cast; no basic attack begins meanwhile (see `attack_profile`).
        a.set_attack_timing(cooldown, Some(now + 2. * DT));
    }
}

fn in_radius(b: &Battle, j: usize, x: f64, y: f64, r: f64) -> bool {
    let (tx, ty) = b.actors()[j].position();
    let (dx, dy) = (tx - x, ty - y);
    dx * dx + dy * dy <= r * r + 1e-9
}

fn dealt(b: &mut Battle, i: usize, target: usize, p: &Params) {
    // Each attack that deals damage adds a stack on
    // its target, up to five. The simulation drops
    // the old target's stacks when switching targets.
    if p.chained > 0.
        && let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>()
    {
        let before = s
            .charge
            .filter(|(t, _)| *t == target)
            .map_or(0., |(_, n)| n);
        s.charge = Some((target, (before + 1.).min(p.charge_cap)));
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
            let mut distance = p.chain_range;
            for j in 0..b.actors().len() {
                if !b.enemy_area_selectable(i, j)
                    || seen.contains(&j)
                    || !in_radius(b, j, x, y, p.chain_range)
                {
                    continue;
                }
                let (tx, ty) = b.actors()[j].position();
                let d = hypot(tx - x, ty - y);
                if d <= p.chain_range + 1e-9 && (nearest.is_none() || d < distance - 1e-9) {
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
            weather: 0.,
            discharge: p.discharge_initial,
            cast: None,
            power: None,
            spawn_col: col,
        });
        b.schedule_boss_mirror(i, MIRROR_BRANCH);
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
            a.enemy_definition()
                .and_then(|d| d.attack_swing(a.interval()))
                .map_or(0., |(_, rest)| rest)
        };
        if event.is_attack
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
                let stacks = s.charge.filter(|(t, _)| *t == j).map_or(0., |(_, n)| n);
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
