use super::helpers::{elem, hurt};
use super::*;
use simcore_engine::engine::stage::{COLS, ROWS};
use simcore_model::{grid::Tile, math::hypot};

const SHIELD: &str = "reg:shield";
const MIRROR_BRANCH: &str = "boss_battle_multi_player";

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
    spawn_col: i32,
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

    let can_cast = b.actors()[i].can_cast_enemy_skill(b.time(), true);
    let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>() else {
        return;
    };
    s.discharge -= DT;
    if s.discharge <= 1e-9 && can_cast {
        s.discharge = p.discharge_period;
        let (x, y) = b.actors()[i].position();
        let targets: Vec<_> = (0..b.actors().len())
            .filter(|&j| b.enemy_area_selectable(i, j) && in_radius(b, j, x, y, p.discharge_radius))
            .collect();
        for j in targets {
            arts_and_neural(b, i, j, p.discharge_scale, p.discharge_element);
        }
    }
}

fn in_radius(b: &Battle, j: usize, x: f64, y: f64, r: f64) -> bool {
    let (tx, ty) = b.actors()[j].position();
    let (dx, dy) = (tx - x, ty - y);
    dx * dx + dy * dy <= r * r + 1e-9
}

fn dealt(b: &mut Battle, i: usize, target: usize, p: &Params) {
    // aceel[trigger-atk-stack] ON_AFTER_OUTPUT_DAMAGE (attack family) casts Charge, whose SameTargetStackBuffAttachment
    // adds one aceel[atk-stack] to the target. [ASSUMED] switching targets drops the old target's stacks (the
    // attachment's name; its code was not read). Cap Charge.max_stack_cnt 5 (the buff's maxStackCnt is 6).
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
            spawn_col: col,
        });
        b.schedule_boss_mirror(i, MIRROR_BRANCH);
    }),
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        if let Some(p) = ability.config::<Params>() {
            tick(b, i, p);
        }
    }),
    hit_out: Some(|b, i, j, ability, event| {
        if event.is_attack
            && let Some(p) = ability.config::<Params>()
            && let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>()
        {
            if std::mem::take(&mut s.boost) {
                event.multiplier *= p.boosted;
            }
            if p.chained > 0. {
                // aceel[self-stack] ON_CALCULATE_DAMAGE: AtkScaleUp by Charge.atk x the MAIN_TARGET's aceel[atk-stack]
                // count + 1, before DEF / RES. The stack is added after the damage (dealt), so the first hit on a target
                // is x1.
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
