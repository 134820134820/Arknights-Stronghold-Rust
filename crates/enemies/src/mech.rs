use super::helpers::{area_allies, hurt};
use super::*;
use simcore_model::{grid::Tile, math::hypot};
use std::collections::HashSet;

const ARMOR: &str = "enemy_9027_acfnca";
const GEAR: &str = "enemy_9028_acfncb";
/// Squad summon skill timing: 3.466667 s cast duration with the summon event at 2.0 s.
/// The attack interval exceeds the cast length, so the cast plays unscaled.
const SQUAD_CAST: f64 = 3.466667;
const SQUAD_EVENT: f64 = 2.;
// Fallback edges when a plate has no assigned destination.
const PLATE_LEFT_EDGE: f64 = 0.2;
const PLATE_RIGHT_EDGE: f64 = simcore_engine::engine::stage::COLS as f64 - 1.2;
const CHAIN_RANGE: f64 = 2.5;
const PLATE_HALF: f64 = 1.475;
const SLAM_HALF: f64 = 0.45;
const BOUND_HALF: f64 = 1.45;
const AROUND: [Tile; 9] = [
    (0, 0),
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
    (1, -1),
];

#[derive(Debug)]
pub(super) enum Params {
    Leader {
        hidden: bool,
        half: f64,
        cut: f64,
        gear: String,
        jumps: usize,
        chain: f64,
        armor_launch: f64,
        armor_repeat: f64,
        armor_sp: f64,
        squad_clock: f64,
        squad_period: f64,
        squad_sp: bool,
        squad_count: usize,
    },
    Armor {
        speed: f64,
        threshold: f64,
        step: f64,
        drift: f64,
        limit: u32,
        slam: f64,
        bound: f64,
        launch_sp: f64,
    },
    Gear(f64),
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let talent = |key, default| input.talent_or(key, default);
    match input.key {
        ARMOR => Params::Armor {
            speed: talent("MoveSpeed.move_speed", 5.),
            threshold: talent("Init.damage_threshold", 500.),
            step: talent("Init.move_step", 0.05),
            drift: talent("Init.max_offset_per_second", 0.5),
            limit: talent("Falldown.max_valid_stack_cnt", 5.) as u32,
            slam: num(&input.skill("FalldownImpl")["bb"], "atk_scale", 1.),
            bound: num(&input.skill("Bound")["bb"], "attack_speed", -100.),
            launch_sp: num(input.skill("Launch"), "spCost", f64::INFINITY),
        },
        GEAR => Params::Gear(talent("FirstAtkDouble.damage_scale", 2.)),
        _ => {
            let squad = input.skill("SommonSquad");
            let squad_cd = num(squad, "cooldown", 0.);
            let launch = input.skill("LaunchArmor");
            Params::Leader {
                hidden: input.key.ends_with("_2"),
                half: talent("Armor.hp_ratio", 0.),
                cut: talent("Armor.damage_scale", 0.5),
                gear: squad["bbStr"]["enemy_key"]
                    .as_str()
                    .or(input.record["gear"].as_str())
                    .unwrap_or(GEAR)
                    .to_owned(),
                jumps: (talent("Summon.attack@hit_times", 0.) as usize).min(8),
                chain: talent("Summon.attack@chain.atk_scale", 0.8),
                armor_launch: num(launch, "initCooldown", f64::INFINITY),
                armor_repeat: num(launch, "cooldown", f64::INFINITY),
                armor_sp: num(input.skill("SkSummonArmor"), "spCost", f64::INFINITY),
                squad_clock: if squad_cd > 0. {
                    num(squad, "initCooldown", 0.)
                } else {
                    num(squad, "spCost", f64::INFINITY)
                },
                squad_period: if squad_cd > 0. {
                    squad_cd
                } else {
                    num(squad, "spCost", f64::INFINITY)
                },
                squad_sp: squad_cd <= 0.,
                squad_count: (num(&squad["bb"], "cnt", 4.) as usize).min(4),
            }
        }
    }
}

#[derive(Debug)]
struct Leader {
    first: bool,
    armed: bool,
    launch: f64,
    replace: f64,
    squad: f64,
    cast: Option<SquadCast>,
}
/// A squad cast in progress: time since it began, the tiles locked when it began, whether the parts are out.
#[derive(Debug)]
struct SquadCast {
    clip: super::helpers::AttackClip,
    targets: [Option<Tile>; 2],
}
#[derive(Debug)]
struct Plate {
    parent: Option<usize>,
    dir: f64,
    dest: Option<f64>,
    launched: bool,
    stopped: bool,
    launch: f64,
    passed: HashSet<usize>,
    damage: f64,
    drift_stacks: u32,
    pending: f64,
}
#[derive(Debug, Default)]
struct GearUsed(bool);

fn castable(b: &Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    a.alive && !a.is_hidden() && !a.flag(Flag::Stun) && !a.flag(Flag::Unbalanced) && !a.is_born()
}

fn part(
    b: &mut Battle,
    parent: usize,
    key: &str,
    route: Value,
    position: Option<(f64, f64)>,
) -> Option<usize> {
    let input = b.actors()[parent].spawn_input();
    // Summoned parts inherit the round's full health and attack multipliers
    // (only the leader itself uses the boss HP pool).
    let mods = b.boss_summon_mods_for(parent, 1.);
    b.spawn_boss_enemy(
        json!({
            "enemyKey": key, "tag": "part", "countInTotal": false, "mods": mods,
            "ownerPlayerId": b.actor_player_id(parent), "sourcePlayerId": input["sourcePlayerId"],
            "route": route,
        }),
        position,
    )
}

fn gear(b: &mut Battle, i: usize, key: &str, tile: Tile, target: Tile) -> bool {
    let grid = b.battlefield();
    if !grid.ground_passable(tile) {
        return false;
    }
    // Prepend a MOVE checkpoint on the targeted operator's tile when reachable on ground.
    let via =
        (grid.ground_passable(target) && grid.ground_reachable(tile, target)).then_some(target);
    let left = f64::from(tile.1) < b.actors()[i].x.round();
    let branch = b.boss_branch_route(if left { "left_acfncb" } else { "right_acfncb" });
    let route = match branch {
        Some(branch) => {
            let mut checkpoints = vec![json!(["MOVE", branch["start"]])];
            if let Some(via) = via {
                checkpoints.insert(0, json!(["MOVE", via]));
            }
            json!({"start":tile,"end":branch["end"],"checkpoints":checkpoints})
        }
        None => {
            let grid = b.battlefield();
            let [r0, r1, c0, c1] = grid.rect;
            let goal = (c0..=c1)
                .flat_map(|col| (r0..=r1).map(move |row| (row, col)))
                .filter(|&p| grid.is_goal(p));
            let end = if left {
                goal.min_by_key(|p| (p.1, p.0))
            } else {
                goal.min_by_key(|p| (-p.1, p.0))
            }
            .unwrap_or(tile);
            match via {
                Some(via) => json!({"start":tile,"end":end,"checkpoints":[["MOVE",via]]}),
                None => json!({"start":tile,"end":end}),
            }
        }
    };
    part(b, i, key, route, None).is_some()
}

fn gear_near(b: &mut Battle, i: usize, target: usize, key: &str) {
    let (r, c) = b.actors()[target].tile();
    for (dr, dc) in AROUND {
        if gear(b, i, key, (r + dr, c + dc), (r, c)) {
            break;
        }
    }
}

fn plates(b: &Battle, i: usize) -> impl Iterator<Item = usize> + '_ {
    b.actors().iter().enumerate().filter_map(move |(j, a)| {
        (a.alive
            && a.content()
                .get::<Plate>()
                .is_some_and(|p| p.parent == Some(i)))
        .then_some(j)
    })
}

fn armor_pair(b: &mut Battle, i: usize) {
    let (x, y) = b.actors()[i].position();
    let [_, _, c0, c1] = b.battlefield().rect;
    for dir in [-1., 1.] {
        let point = (x + 2. * dir, y + 1.);
        let end = [point.1, point.0];
        if let Some(j) = part(
            b,
            i,
            ARMOR,
            json!({"start":end,"end":end,"checkpoints":[["WAIT",99999]]}),
            Some(point),
        ) && let Some(plate) = b.actor_mut(j).content_mut().get_mut::<Plate>()
        {
            plate.parent = Some(i);
            plate.dir = dir;
            plate.dest = Some((x + 7. * dir).clamp(f64::from(c0), f64::from(c1)));
        }
    }
}

fn kill_plates(b: &mut Battle, i: usize) {
    let ids: Vec<_> = plates(b, i).collect();
    for j in ids {
        b.kill_wave_actor(j, None);
    }
}

fn highest_block(b: &Battle, i: usize, side: i32) -> Option<Tile> {
    let col = b.actors()[i].tile().1;
    let blocker = b.actors()[i].blocker();
    b.actors()
        .iter()
        .enumerate()
        .filter(|&(j, a)| (a.tile().1 - col).signum() == side && b.enemy_can_target(i, j, true))
        .max_by(|&(j, a), &(k, z)| {
            a.block_capacity()
                .total_cmp(&z.block_capacity())
                .then((Some(j) == blocker).cmp(&(Some(k) == blocker)))
                .then_with(|| {
                    a.enemy_target_priority()
                        .0
                        .total_cmp(&z.enemy_target_priority().0)
                })
                .then(
                    a.enemy_target_priority()
                        .1
                        .cmp(&z.enemy_target_priority().1),
                )
                .then(k.cmp(&j))
        })
        .map(|(_, a)| a.tile())
}

fn leader_tick(b: &mut Battle, i: usize, p: &Params) {
    let Params::Leader {
        hidden,
        half,
        gear: key,
        armor_repeat,
        armor_sp,
        squad_period,
        squad_sp,
        squad_count,
        ..
    } = p
    else {
        return;
    };
    let can_cast = castable(b, i) && b.actors()[i].can_cast_enemy_skill(b.time(), false);
    let has_plates = plates(b, i).next().is_some();
    let low = *half > 0. && b.actors()[i].hp_ratio() < *half;
    // Squad summon casts in place of a basic attack on the frame the basic attack would begin.
    let (cooldown, wind) = {
        let a = &b.actors()[i];
        let wind = if a.attack_cycle() {
            0.
        } else {
            a.enemy_definition()
                .and_then(|d| d.attack_swing(a.interval()))
                .map_or(0., |(wind, _)| wind)
        };
        (a.attack_cooldown(), wind)
    };
    let attack_due = cooldown <= 1e-9 || (cooldown > wind + 1e-9 && cooldown - DT <= wind + 1e-9);
    let Some(s) = b.actor_mut(i).content_mut().get_mut::<Leader>() else {
        return;
    };
    let summon = s.first && *hidden || low && !s.armed;
    s.first = false;
    s.armed |= low;
    let mut launch = false;
    let mut replace = false;
    let mut squad = false;
    // Casting pauses squad cooldown recovery and restarts the basic attack interval when finished.
    let mut fire = None;
    let mut cast_end = false;
    if let Some(cast) = s.cast.as_mut() {
        let (on_attack, ended) = cast.clip.advance(DT, can_cast, SQUAD_EVENT, SQUAD_CAST);
        if on_attack {
            fire = Some(cast.targets);
        }
        if ended {
            s.cast = None;
            s.squad = *squad_period;
            cast_end = true;
        }
    } else if can_cast {
        s.squad -= DT;
        squad = s.squad <= 1e-9 && attack_due;
    }
    if can_cast {
        s.launch -= DT;
        s.replace -= DT;
        launch = s.launch <= 1e-9 && (has_plates || summon);
        replace = s.replace <= 1e-9;
        if launch {
            s.launch = *armor_repeat;
        }
        if replace {
            s.replace = *armor_sp;
        }
    }
    if summon {
        armor_pair(b, i);
    }
    if launch {
        let ids: Vec<_> = plates(b, i).collect();
        for j in ids {
            if let Some(plate) = b.actor_mut(j).content_mut().get_mut::<Plate>() {
                plate.launched = true;
            }
        }
    }
    if replace {
        kill_plates(b, i);
        armor_pair(b, i);
    }
    if cast_end {
        // The next basic attack begins one full interval after the cast ends and lands its wind-up later.
        let a = b.actor_mut(i);
        a.set_attack_timing(a.interval() + wind, None);
    }
    if squad {
        let targets = [highest_block(b, i, -1), highest_block(b, i, 1)];
        if let Some(s) = b.actor_mut(i).content_mut().get_mut::<Leader>() {
            if targets.iter().any(Option::is_some) {
                s.cast = Some(SquadCast {
                    clip: Default::default(),
                    targets,
                });
            } else if *squad_sp {
                s.squad = *squad_period;
            }
        }
    }
    // Parts spawn at the cast's summon event around the tiles locked at cast start.
    for (r, c) in fire.into_iter().flatten().flatten() {
        for &(dr, dc) in &AROUND[1..=(*squad_count).min(4)] {
            gear(b, i, key, (r + dr, c + dc), (r, c));
        }
    }
}

fn apply_bound(b: &mut Battle, i: usize, parent: usize, aspd: f64) {
    let mut alive = plates(b, parent);
    let Some(first) = alive.next() else { return };
    let Some(other) = alive.next() else { return };
    if first != i
        || ![first, other].iter().any(|&j| {
            b.actors()[j]
                .content()
                .get::<Plate>()
                .is_some_and(|p| p.stopped)
        })
    {
        return;
    }
    drop(alive);
    let (x, y) = b.actors()[i].position();
    let ox = b.actors()[other].x;
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        if a.alive
            && !a.is_enemy()
            && !a.is_device()
            && a.x >= x.min(ox) - 1e-6
            && a.x <= x.max(ox) + 1e-6
            && (a.y - y).abs() <= BOUND_HALF
        {
            let mut buff = Buff::new("reg:bound", json!({"aspd":aspd}));
            buff.left = 0.35;
            b.actor_mut(j).put(buff);
        }
    }
}

fn plate_tick(b: &mut Battle, i: usize, p: &Params) {
    let Params::Armor {
        speed,
        drift,
        limit,
        slam,
        bound,
        ..
    } = p
    else {
        return;
    };
    let can_cast = castable(b, i);
    let born = b.actors()[i]
        .buffs()
        .iter()
        .any(|buff| buff.key == simcore_engine::engine::BORN_STATE);
    let (x, y) = b.actors()[i].position();
    let Some(s) = b.actor_mut(i).content_mut().get_mut::<Plate>() else {
        return;
    };
    let parent = s.parent;
    let mut next = x;
    let mut slammed = false;
    if s.launched && !s.stopped && !born {
        let amount = s.pending.abs().min(drift * DT) * s.pending.signum();
        s.pending -= amount;
        next += s.dir * speed * DT + amount;
        let centre = next - s.dir * 0.5;
        let mut passed = std::mem::take(&mut s.passed);
        let edge = s
            .dest
            .map_or(next < PLATE_LEFT_EDGE || next > PLATE_RIGHT_EDGE, |d| {
                if s.dir < 0. { next <= d } else { next >= d }
            });
        if edge && let Some(dest) = s.dest {
            next = dest;
        }
        for (j, a) in b.actors().iter().enumerate() {
            if a.alive
                && !a.is_enemy()
                && !a.is_device()
                && (a.x - centre).abs() <= 0.5 + 1e-9
                && (a.y - y).abs() <= PLATE_HALF
            {
                passed.insert(j);
            }
        }
        slammed = edge || passed.len() >= *limit as usize;
        if let Some(s) = b.actor_mut(i).content_mut().get_mut::<Plate>() {
            s.passed = passed;
            s.stopped = slammed;
        }
        b.reposition_enemy(i, (next, y));
    }
    if slammed {
        let a = b.actor_mut(i);
        a.remove("reg:hold");
        let mut stop = Buff::new("reg:flyhold", Value::Null);
        stop.flags = json!({"noMove":true});
        stop.persist = true;
        a.put(stop);
        let targets: Vec<_> = area_allies(b, i, next, y, PLATE_HALF + SLAM_HALF)
            .filter(|&j| {
                (b.actors()[j].x - next).abs() <= SLAM_HALF + 1e-9
                    && (b.actors()[j].y - y).abs() <= PLATE_HALF
            })
            .collect();
        for j in targets {
            hurt(
                b,
                Some(i),
                j,
                b.actors()[i].attack() * slam,
                DamageType::Phys,
            );
        }
    }
    if let Some(parent) = parent {
        if b.actors()[parent].alive
            && hypot(next - b.actors()[parent].x, y - b.actors()[parent].y) < 0.7
        {
            kill_plates(b, parent);
        }
        apply_bound(b, i, parent, *bound);
    }
    if can_cast && let Some(s) = b.actor_mut(i).content_mut().get_mut::<Plate>() {
        s.launch -= DT;
        if s.launch <= 1e-9 {
            s.launched = true;
        }
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| match ability.config::<Params>() {
        Some(Params::Leader {
            armor_launch,
            armor_sp,
            squad_clock,
            ..
        }) => b.actor_mut(i).content_mut().insert(Leader {
            first: true,
            armed: false,
            launch: *armor_launch,
            replace: *armor_sp,
            squad: *squad_clock,
            cast: None,
        }),
        Some(Params::Armor { launch_sp, .. }) => {
            let a = b.actor_mut(i);
            let mut hold = Buff::new("reg:hold", Value::Null);
            hold.flags = json!({"untargetable":true,"noMove":true});
            hold.persist = true;
            a.put(hold);
            a.content_mut().insert(Plate {
                parent: None,
                dir: 1.,
                dest: None,
                launched: false,
                stopped: false,
                launch: *launch_sp,
                passed: HashSet::new(),
                damage: 0.,
                drift_stacks: 0,
                pending: 0.,
            });
        }
        // Parts inherit their 1 s born delay from EnemyDef::born_delay.
        Some(Params::Gear(_)) => b.actor_mut(i).content_mut().insert(GearUsed::default()),
        None => {}
    }),
    attack_profile: Some(|a, ability| EnemyAttackProfile {
        projectile_speed: matches!(ability.config::<Params>(), Some(Params::Leader { .. }))
            .then_some(4.),
        radius: matches!(ability.config::<Params>(), Some(Params::Leader { .. })).then_some(30.),
        // No basic attack begins while the squad cast runs.
        suppress: a
            .content()
            .get::<Leader>()
            .is_some_and(|s| s.cast.is_some()),
        ..Default::default()
    }),
    tick: Some(|b, i, ability| match ability.config::<Params>() {
        Some(p @ Params::Leader { .. }) => leader_tick(b, i, p),
        Some(p @ Params::Armor { .. }) => plate_tick(b, i, p),
        _ => {}
    }),
    incoming: Some(|b, i, ability, event| {
        if let Some(Params::Leader { cut, .. }) = ability.config::<Params>()
            && 0. < *cut
            && *cut < 1.
            && let Some(src) = event.source
        {
            let x = b.actors()[i].x;
            let side = (b.actors()[src].x - x).partial_cmp(&0.);
            if b.actors()[src].x != x
                && plates(b, i).any(|j| (b.actors()[j].x - x).partial_cmp(&0.) == side)
            {
                event.multiplier *= cut;
            }
        }
    }),
    hit_out: Some(|b, i, _, ability, event| {
        if let Some(Params::Gear(scale)) = ability.config::<Params>()
            && event.is_attack
            && !b.actors()[i].flag(Flag::Silence)
            && let Some(used) = b.actor_mut(i).content_mut().get_mut::<GearUsed>()
            && !used.0
        {
            used.0 = true;
            event.multiplier *= scale;
        }
    }),
    dealt: Some(
        |b, i, target, ability, event, _| match ability.config::<Params>() {
            Some(Params::Gear(_)) => {
                if let Some(used) = b.actor_mut(i).content_mut().get_mut::<GearUsed>() {
                    used.0 = true;
                }
            }
            Some(Params::Leader {
                gear: key,
                jumps,
                chain,
                ..
            }) => {
                gear_near(b, i, target, key);
                let mut from = target;
                let mut seen = vec![target];
                let mut mul = *chain;
                for _ in 0..*jumps {
                    let (x, y) = b.actors()[from].position();
                    let next = area_allies(b, i, x, y, CHAIN_RANGE)
                        .filter(|j| !seen.contains(j))
                        .map(|j| (j, hypot(b.actors()[j].x - x, b.actors()[j].y - y)))
                        .filter(|(_, d)| *d <= CHAIN_RANGE + 1e-9)
                        .min_by(|(j, d), (k, e)| {
                            if (d - e).abs() <= 1e-9 {
                                j.cmp(k)
                            } else {
                                d.total_cmp(e)
                            }
                        })
                        .map(|(j, _)| j);
                    let Some(next) = next else { break };
                    seen.push(next);
                    hurt(
                        b,
                        Some(i),
                        next,
                        b.actors()[i].attack() * mul,
                        if event.kind == DamageType::Arts {
                            DamageType::Arts
                        } else {
                            DamageType::Phys
                        },
                    );
                    gear_near(b, i, next, key);
                    from = next;
                    mul *= chain;
                }
            }
            _ => {}
        },
    ),
    taken: Some(|b, i, ability, _, amount| {
        if let Some(Params::Armor {
            threshold,
            limit,
            step,
            ..
        }) = ability.config::<Params>()
            && *threshold > 0.
            && amount > 0.
            && let Some(s) = b.actor_mut(i).content_mut().get_mut::<Plate>()
            && s.launched
        {
            s.damage += amount;
            while s.drift_stacks < *limit && s.damage + 1e-9 >= *threshold {
                s.damage -= threshold;
                s.drift_stacks += 1;
                s.pending -= s.dir * step;
            }
        }
    }),
    ..Hooks::EMPTY
};
