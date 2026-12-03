use super::*;
use serde_json::json;
use simcore_engine::engine::TileCoverage;
use simcore_engine::engine::{Actor, Battle, Buff, DamageEvent, RedeployCost, StatusEvent};
use simcore_model::grid::Tile;
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_doroth_1", "skchr_doroth_2", "skchr_doroth_3"];
const TRAP: &str = "token_10025_doroth_recttp";
const FULL: &str = "talent:doroth:full";
const DREAM: &str = "talent:doroth:dream";
const WATCH: f64 = 0.25;
const X6: &[[i32; 2]] = &[
    [2, 0],
    [1, 0],
    [0, -2],
    [0, -1],
    [0, 0],
    [0, 1],
    [0, 2],
    [-1, 0],
    [-2, 0],
];

#[derive(Debug)]
struct Dorothy {
    limit: usize,
    stock: usize,
    skill_stock: usize,
    on_deploy: usize,
    dream: f64,
    dream_max: usize,
    double_prob: f64,
    double_scale: f64,
    extra_prob: f64,
    extra_count: usize,
    extra_grid: Option<Range>,
}

#[derive(Debug)]
struct Resonator {
    scale: f64,
    effect: Effect,
    respawn: f64,
}

#[derive(Debug)]
enum Effect {
    Clear {
        defense: f64,
        duration: f64,
    },
    Quicksand {
        single: usize,
        duration: f64,
        alternate: f64,
    },
    Resonance {
        area: Range,
        sluggish: f64,
        delay: f64,
    },
}

#[derive(Debug, Default)]
struct Stock {
    held: usize,
    ready_at: f64,
    full_dream: bool,
}

#[derive(Debug, Default)]
struct TrapState {
    fired: bool,
    pending: bool,
    double: bool,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let trait_bb = &d["traitBb"];
    let module = &d["moduleTalents"];
    let limit = n(&d["summonDeckStats"][TRAP], "deployLimit", 0.);
    k.kind = SkillKind::Instant;
    k.rule = SkillTrigger::SpFull;
    u.kit_config = Some(Rc::new(Dorothy {
        limit: if limit > 0. {
            limit.floor() as usize
        } else {
            usize::MAX
        },
        stock: n(t0, "cnt", 0.).floor().max(0.) as usize,
        skill_stock: n(&d["skill"]["bb"], "cnt", 1.).floor().max(1.) as usize,
        on_deploy: n(t0, "attack@max_cnt", 0.).floor().max(0.) as usize,
        dream: n(t1, "atk", 0.),
        dream_max: n(t1, "max_stack_cnt", 0.).floor().max(0.) as usize,
        double_prob: n(trait_bb, "prob", 0.),
        double_scale: n(trait_bb, "atk_scale", 1.),
        extra_prob: n(module, "prob", 0.),
        extra_count: n(module, "max_cnt", 0.).floor().max(0.) as usize,
        extra_grid: grid(&d["moduleRange"]),
    }));
    u.uses_ground_path_tiles = true;
    u.board_token = Some(board_trap);
    Ok(())
}

fn trap_kit(u: &mut UnitContent, d: &Value) {
    let skill = &d["skill"];
    let bb = &skill["bb"];
    let duration = n(bb, "duration", 0.);
    let effect = match skill["id"].as_str() {
        Some("sktok_doroth_2") => Effect::Quicksand {
            single: n(bb, "cnt_2", 1.).floor().max(1.) as usize,
            duration,
            alternate: n(bb, "duration_2", duration),
        },
        Some("sktok_doroth_3") => Effect::Resonance {
            area: grid(&skill["rangeGrid"]).unwrap_or_else(|| X6.to_vec()),
            sluggish: n(bb, "sluggish", 0.),
            delay: n(bb, "interval", 2.), // S3_DELAY.
        },
        _ => Effect::Clear {
            defense: -n(bb, "def", 0.),
            duration,
        },
    };
    u.kit_config = Some(Rc::new(Resonator {
        scale: n(bb, "atk_scale", 0.),
        effect,
        respawn: u.stats.respawn_time.max(0.),
    }));
    u.skill = None;
    u.profile.no_attack = true;
}

fn spawned_trap_kit(u: &mut UnitContent, d: &Value) {
    trap_kit(u, d);
    u.install_owned_hooks = Some(install_trap_tick);
}

fn install_trap_tick(b: &mut Battle, j: usize) {
    b.hooks_mut().on_tick.on_owned(j, 0, false, |b, _| {
        if let Some(j) = b.hook_owner() {
            trap_tick(b, j);
        }
    });
}

fn board_trap(_: &UnitContent, u: &mut UnitContent, d: &Value) -> Result<bool, String> {
    if u.id != TRAP {
        return Ok(false);
    }
    trap_kit(u, d);
    Ok(true)
}

fn traps(b: &Battle, i: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.summon_owner() == Some(i) && a.unit_config::<Resonator>().is_some())
        .map(|(j, _)| j)
        .collect()
}

fn up(b: &Battle, i: usize) -> bool {
    b.actors()[i].alive && !b.actors()[i].hidden
}

fn on_tile(a: &Actor, (r, c): Tile) -> bool {
    if a.enemy_shape().is_some() {
        a.body_tile_reach((r, c)) == 0
    } else {
        (a.x - f64::from(c)).abs() <= 0.5 && (a.y - f64::from(r)).abs() <= 0.5
    }
}

fn ground_enemy(b: &Battle, p: Tile) -> bool {
    b.actors()
        .iter()
        .any(|a| a.alive && a.is_enemy() && !a.hidden && !a.is_flying() && on_tile(a, p))
}

fn summon(b: &mut Battle, i: usize, count: usize, limit: usize, grid: Option<&[[i32; 2]]>) {
    let occupied = traps(b, i)
        .into_iter()
        .filter(|&j| {
            let a = &b.actors()[j];
            // Keep space for placed pieces before their first deployment and when they are waiting.
            a.alive || !a.uid().is_null()
        })
        .count();
    let count = count.min(limit.saturating_sub(occupied));
    if count == 0 {
        return;
    }
    let mut tiles = if let Some(grid) = grid {
        b.free_ground_tiles_in_grid(i, grid, false)
    } else {
        b.range_tiles_of(i)
            .filter(|p| b.battlefield().can_stand(*p) && !b.reserved(*p, None))
            .collect()
    };
    tiles.retain(|&p| !ground_enemy(b, p));
    let paths = b.ground_path_tiles();
    b.shuffle_tiles(&mut tiles);
    tiles.sort_by_key(|p| !paths.contains(p));
    let mut left = count;
    for p in tiles {
        if b.spawn_kit_token(i, TRAP, p, spawned_trap_kit).is_some() {
            left -= 1;
            if left == 0 {
                break;
            }
        }
    }
}

fn extra(b: &mut Battle, i: usize) {
    let Some(c) = b.actors()[i].unit_config::<Dorothy>() else {
        return;
    };
    let (prob, n, limit, grid) = (c.extra_prob, c.extra_count, c.limit, c.extra_grid.clone());
    if prob > 0. && n > 0 && up(b, i) && b.rng_draw() < prob {
        summon(b, i, n, limit, grid.as_deref());
    }
}

fn dream(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Dorothy>() else {
        return;
    };
    if !up(b, i) || c.dream <= 0. || c.dream_max == 0 {
        return;
    }
    let max = c.dream_max;
    let held = a.buffs().iter().find(|f| f.key == DREAM);
    let stacks = held.map_or(0, |f| f.stacks);
    if stacks >= max {
        return;
    }
    let mut f = held
        .cloned()
        .unwrap_or_else(|| Buff::new(DREAM, json!({"atkPct":c.dream})));
    f.stacks = stacks + 1;
    b.actor_mut(i).put(f);
    let stock = b.actor_mut(i).content_mut().get_or_default::<Stock>();
    if stacks + 1 == max && !stock.full_dream {
        stock.full_dream = true;
        for j in traps(b, i) {
            let a = &b.actors()[j];
            if a.alive && !a.uid().is_null() {
                extra(b, i);
            }
        }
    }
}

fn hurt(b: &mut Battle, j: usize, e: usize, kind: DamageType, amount: f64) {
    let mut hit = DamageEvent::new(Some(j), kind, amount);
    hit.is_skill = true;
    hit.tags.extend(["summon", "trap", "doroth:trap"]);
    b.deal_damage(e, hit);
}

fn fire(b: &mut Battle, i: usize, j: usize, trigger: Option<usize>) {
    if !b.actors()[j].alive {
        return;
    }
    let state = b.actor_mut(j).content_mut().get_or_default::<TrapState>();
    if state.fired {
        return;
    }
    state.fired = true;
    let double = state.double;
    let Some(c) = b.actors()[i].unit_config::<Dorothy>() else {
        return;
    };
    let double_scale = if double { c.double_scale } else { 1. };
    let Some(t) = b.actors()[j].unit_config::<Resonator>() else {
        return;
    };
    let primary = !matches!(t.effect, Effect::Resonance { .. });
    if primary {
        dream(b, i);
    }
    let a = &b.actors()[j];
    let Some(t) = a.unit_config::<Resonator>() else {
        return;
    };
    let amount = b.actors()[i].attack() * double_scale * t.scale;
    match &t.effect {
        Effect::Clear { defense, duration } => {
            let (defense, duration) = (*defense, *duration);
            if let Some(e) = trigger.filter(|&e| b.actors()[e].alive) {
                hurt(b, j, e, DamageType::Phys, amount);
                if defense > 0. && duration > 0. {
                    let mut s = StatusEvent::new(Status::DefDown, duration);
                    s.value = Some(defense);
                    b.apply_status(Some(j), e, s);
                }
            }
        }
        Effect::Quicksand {
            single,
            duration,
            alternate,
        } => {
            let victims: Vec<_> = b
                .centre_foes_in_radius(a.position(), 1.2)
                .into_iter()
                .filter(|&e| !b.actors()[e].is_flying() && b.can_target_with_profile(j, e))
                .collect();
            let span = if victims.len() == *single {
                *alternate
            } else {
                *duration
            };
            for e in victims {
                hurt(b, j, e, DamageType::Phys, amount);
                if span > 0. {
                    b.status(j, e, Status::Bind, span);
                }
            }
        }
        Effect::Resonance {
            area,
            sluggish,
            delay,
        } => {
            let (area, span, delay) = (area.clone(), *sluggish, *delay);
            // x-6 is a cross centred on the trap, so facing leaves the tile set unchanged.
            let (r, c) = a.tile();
            let tiles: Vec<_> = area.iter().map(|p| (r + p[0], c + p[1])).collect();
            for e in b.enemies_on_tiles(&tiles, TileCoverage::Occupied, false) {
                hurt(b, j, e, DamageType::Arts, amount);
                if span > 0. {
                    b.status(j, e, Status::Sluggish, span);
                }
            }
            for next in traps(b, i) {
                let n = &b.actors()[next];
                if !n.alive || !tiles.contains(&n.tile()) {
                    continue;
                }
                let seq = n.deployment();
                let state = b
                    .actor_mut(next)
                    .content_mut()
                    .get_or_default::<TrapState>();
                if state.fired || state.pending {
                    continue;
                }
                state.pending = true;
                b.after_effect(delay, false, move |b| {
                    if b.actors()[next].deployment() == seq {
                        fire(b, i, next, None);
                    }
                });
            }
            dream(b, i);
        }
    }
    b.withdraw_token(j);
}

fn watch(b: &mut Battle, i: usize, limit: usize) {
    let Some(c) = b.actors()[i].content().get::<Stock>() else {
        return;
    };
    if !up(b, i) || c.held == 0 || b.time() + 1e-9 < c.ready_at {
        return;
    }
    let pieces = traps(b, i);
    if pieces.iter().filter(|&&j| b.actors()[j].alive).count() >= limit {
        return;
    }
    let mut waiting: Vec<_> = pieces
        .into_iter()
        .filter(|&j| !b.actors()[j].alive && !b.actors()[j].uid().is_null())
        .collect();
    waiting.sort_by_key(|&j| b.actors()[j].uid().as_u64());
    for j in waiting {
        if ground_enemy(b, b.actors()[j].home_tile()) {
            continue;
        }
        if b.redeploy_home(j, RedeployCost::BeforeDeploy) {
            b.actor_mut(i).content_mut().get_or_default::<Stock>().held -= 1;
            break;
        }
    }
}

fn no_sp(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Dorothy>() else {
        return;
    };
    let want = up(b, i)
        && a.content()
            .get::<Stock>()
            .is_some_and(|s| s.held >= c.limit);
    let has = a.buffs().iter().any(|f| f.key == FULL);
    if want && !has {
        let mut f = Buff::new(FULL, json!({}));
        f.flags = json!({"noSp":true});
        b.actor_mut(i).put(f);
    } else if !want && has {
        b.actor_mut(i).remove(FULL);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Dorothy>() else {
            return;
        };
        let limit = c.limit;
        let placed: Vec<usize> = traps(b, i)
            .into_iter()
            .filter(|&j| !b.actors()[j].uid().is_null())
            .collect();
        for j in placed {
            install_trap_tick(b, j);
        }
        b.every_owned_effect(i, WATCH, false, move |b| {
            watch(b, i, limit);
            true
        });
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            if let Some(i) = b.hook_owner() {
                no_sp(b, i);
            }
        });
    });
    h.on_deploy.on(0, false, |b, j, _| {
        let a = &b.actors()[j];
        if let Some(c) = a
            .unit_config::<Dorothy>()
            .filter(|_| !a.is_move_deployment())
        {
            let (held, made, limit) = (c.stock.min(c.limit), c.on_deploy, c.limit);
            let stock = b.actor_mut(j).content_mut().get_or_default::<Stock>();
            stock.held = held;
            stock.full_dream = false;
            summon(b, j, made, limit, None);
            no_sp(b, j);
        } else if let Some(t) = a.unit_config::<Resonator>()
            && let Some(i) = a.summon_owner()
            && let Some(c) = b.actors()[i].unit_config::<Dorothy>()
        {
            let placed = !a.uid().is_null();
            let respawn = t.respawn;
            let (prob, scale) = (c.double_prob, c.double_scale);
            let double = prob > 0. && scale != 1. && b.rng_draw() < prob;
            b.actor_mut(j).content_mut().insert(TrapState {
                double,
                ..Default::default()
            });
            let when = b.time() + respawn;
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Stock>()
                .ready_at = when;
            if placed {
                extra(b, i);
            }
        }
    });
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Dorothy>().is_some() {
            for j in traps(b, i) {
                b.withdraw_token(j);
            }
        }
    });
    h.on_death.on(-10, false, |b, j| {
        let a = &b.actors()[j];
        if a.unit_config::<Resonator>().is_some() && !a.uid().is_null() {
            b.keep_token_tile(j);
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Dorothy>() {
            let (gain, limit) = (c.skill_stock, c.limit);
            let state = b.actor_mut(i).content_mut().get_or_default::<Stock>();
            state.held = state.held.saturating_add(gain).min(limit);
        }
    });
    h.on_battle_start.on(0, false, |b| {
        for i in 0..b.operator_count() {
            no_sp(b, i);
        }
    });
}

// trapKit tick: canTargetEnemy(t, e, GROUND) runs for every enemy (each read syncs its HP); the earliest spawned one
// standing on the trap's tile sets it off.
fn trap_tick(b: &mut Battle, j: usize) {
    let t = &b.actors()[j];
    if !t.alive || t.unit_config::<Resonator>().is_none() {
        return;
    }
    if t.content().get::<TrapState>().is_some_and(|s| s.fired) {
        return;
    }
    let p = t.tile();
    let Some(i) = t.summon_owner() else { return };
    let mut hit = None;
    for (e, a) in b.actors().iter().enumerate() {
        if a.is_enemy()
            && b.can_target_with_profile(j, e)
            && !a.is_flying()
            && on_tile(a, p)
            && hit.is_none()
        {
            hit = Some(e);
        }
    }
    if let Some(e) = hit {
        fire(b, i, j, Some(e));
    }
}
