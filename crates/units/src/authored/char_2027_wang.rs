use super::*;
use serde_json::json;
use simcore_engine::engine::TileCoverage;
use simcore_engine::engine::{Attr, Battle, Buff, BuffTicker, DamageEvent, RedeployCost};
use simcore_model::grid::Tile;
use std::{collections::BTreeMap, rc::Rc};

pub(super) const SKILLS: &[&str] = &["skchr_wang_1", "skchr_wang_2", "skchr_wang_3"];
const STONE: &str = "token_10064_wang_stone1";
const SIDES: [Tile; 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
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
const FULL: &str = "wang:stockFull";
const SLOW: &str = "wang:slow";
const DOT: &str = "wang:qushi";

#[derive(Debug)]
struct Wang {
    initial: usize,
    cap: usize,
    follower_cap: usize,
    gain: usize,
    stack_cap: usize,
    stack_scale: f64,
    penetration: f64,
    scale: f64,
    duration: f64,
    slow: f64,
    line_reach: i32,
    area: Option<Range>,
    skill: usize,
}
#[derive(Debug)]
struct Stone(f64);
#[derive(Clone, Copy, Debug, Default)]
struct Node {
    seq: u32,
    tile: Tile,
    horizontal: bool,
    vertical: bool,
    stacks: usize,
    actor: Option<usize>,
}
#[derive(Debug, Default)]
struct Board {
    stock: usize,
    seq: u32,
    ammo: usize,
    nodes: Vec<Node>,
}
#[derive(Debug, Default)]
struct Slows(Vec<(f64, f64)>);
#[derive(Debug, Default)]
struct DotResist(BTreeMap<u64, (f64, f64)>);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let bb = &d["skill"]["bb"];
    let stone = &d["summonDeckStats"][STONE];
    let skill = SKILLS
        .iter()
        .position(|&id| id == s.id)
        .ok_or("unknown Wang skill")?;
    s.kind = if skill == 2 {
        SkillKind::Ammo
    } else {
        SkillKind::Instant
    };
    if skill == 2 {
        s.ammo = n(bb, "trigger_time", 20.).max(1.) as usize;
        s.attack.no_attack = true;
        s.range = grid(&d["skill"]["rangeGrid"]);
    } else {
        s.rule = SkillTrigger::SpFull;
    }
    u.kit_config = Some(Rc::new(Wang {
        initial: n(t0, "cnt", 0.).max(0.) as usize,
        cap: n(stone, "deckStack", 7.).max(1.) as usize,
        follower_cap: n(t0, "attack@max_spawn_cnt", 0.).max(0.) as usize,
        gain: n(bb, "cnt", 0.).max(0.) as usize,
        stack_cap: n(t1, "attack@max_trigger_cnt", 3.).max(1.) as usize,
        stack_scale: n(t1, "attack@per_atk_scale", 0.),
        penetration: n(t1, "attack@per_magic_resist_penetrate_fixed", 0.),
        scale: n(
            bb,
            if skill == 2 {
                "atk_scale"
            } else {
                "attack@atk_scale"
            },
            0.,
        ),
        duration: if skill == 0 {
            n(bb, "attack@sluggish", 0.)
        } else {
            n(bb, "attack@duration", 0.)
        },
        slow: n(bb, "attack@move_speed", 0.),
        line_reach: 3,
        area: (skill == 2).then(|| X6.to_vec()),
        skill,
    }));
    u.board_token = Some(board_token);
    u.install_owned_hooks = Some(install_owned);
    Ok(())
}

fn board_token(_: &UnitContent, unit: &mut UnitContent, _: &Value) -> Result<bool, String> {
    if unit.id != STONE {
        return Ok(false);
    }
    unit.kit_config = Some(Rc::new(Stone(unit.stats.respawn_time.max(0.))));
    unit.install_owned_hooks = Some(install_stone);
    unit.terrain_immune = true;
    unit.profile.no_attack = true;
    unit.skill = None;
    unit.initial_token_flags
        .before
        .push(("trait:wangStone", json!({"untargetable":true})));
    Ok(true)
}

fn tile_class(b: &Battle, p: Tile) -> Option<u8> {
    let g = b.battlefield();
    let blocked = g.inside(p) && g.obstacle[(p.0 * 21 + p.1) as usize] & 1 != 0;
    if g.terrain_low(p) && !g.buildable(p) && g.passable(p) {
        Some(0)
    } else if g.terrain_low(p) && (g.can_stand(p) || blocked && g.can_stand_ranged(p)) {
        Some(1)
    } else if g.can_stand_ranged(p) {
        Some(2)
    } else {
        None
    }
}

fn foe_on(b: &Battle, p: Tile, ground: bool) -> bool {
    b.actors().iter().any(|a| {
        a.alive
            && !a.hidden
            && a.is_enemy()
            && (!ground || !a.is_flying())
            && a.body_tile_reach(p) == 0
    })
}

fn add_node(board: &mut Board, tile: Tile, actor: Option<usize>) {
    board.seq += 1;
    board.nodes.push(Node {
        seq: board.seq,
        tile,
        actor,
        ..Default::default()
    });
}

fn available(b: &Battle, board: &Board, tile: Tile) -> Option<u8> {
    if b.occupied_or_down(tile) || board.nodes.iter().any(|n| n.tile == tile) {
        return None;
    }
    tile_class(b, tile)
}

fn drop_followers(
    b: &Battle,
    owner: usize,
    board: &mut Board,
    at: Tile,
    mut n: usize,
    cap: usize,
) -> usize {
    let initial = n;
    let flip = if b.field_mirrored(owner) { -1 } else { 1 };
    while n > 0 && board.nodes.iter().filter(|n| n.actor.is_none()).count() < cap {
        let p = SIDES
            .iter()
            .enumerate()
            .filter_map(|(i, (r, c))| {
                let p = (at.0 + r, at.1 + c * flip);
                available(b, board, p).map(|cls| ((!foe_on(b, p, false), cls, i), p))
            })
            .min_by_key(|&(rank, _)| rank)
            .map(|(_, p)| p);
        let Some(p) = p else { break };
        add_node(board, p, None);
        n -= 1;
    }
    initial - n
}

fn change<F, R>(b: &mut Battle, i: usize, apply: F) -> R
where
    F: FnOnce(&mut Battle, &mut Board) -> R,
{
    let mut board = std::mem::take(b.actor_mut(i).content_mut().get_or_default::<Board>());
    let r = apply(b, &mut board);
    b.actor_mut(i).content_mut().insert(board);
    r
}

fn schedule_return(b: &mut Battle, i: usize, j: usize, delay: f64) {
    b.keep_token_tile(j);
    let at = b.time() + delay;
    let seq = b.actors()[j].deployment();
    b.every_owned_effect(i, 0.25, false, move |b| {
        let a = &b.actors()[j];
        if a.alive || a.deployment() != seq {
            return false;
        }
        let owner = &b.actors()[i];
        let Some(c) = owner.unit_config::<Wang>() else {
            return false;
        };
        if b.time() + 1e-9 < at
            || !owner.alive
            || owner.hidden
            || !owner.content().get::<Board>().is_some_and(|w| w.stock > 0)
        {
            return true;
        }
        let cap = c.follower_cap;
        let home = a.home_tile();
        let active = c.skill == 2 && owner.active && b.range_tiles_of(i).any(|p| p == home);
        if !active && foe_on(b, home, true) {
            return true;
        }
        change(b, i, |_, w| {
            w.nodes.retain(|n| n.actor.is_some() || n.tile != home)
        });
        if !b.redeploy_home(j, RedeployCost::BeforeDeploy) {
            return true;
        }
        let (spent, left) = change(b, i, |b, w| {
            let n = if active { 3.min(w.ammo) } else { 1 };
            let spent = drop_followers(b, i, w, home, n, cap);
            if active {
                w.ammo = w.ammo.saturating_sub(spent);
            }
            (spent, w.ammo)
        });
        // S3 "额外至多部署3枚棋子并消耗等量弹药": the skill's bullets follow her own count (`sk.ammoLeft = w.ammo`), one
        // ammoUsed per bullet spent — the client counts consumed bullets (act1autochess_bond_eff_laterano reads
        // AssignAmmoSkillConsumedCountToBB, a count, not an event per drop), as every other ammo skill here emits one
        // per bullet. The end comes when the count runs out.
        if active
            && spent > 0
            && let Some(k) = b.actors()[i].skill_definition().cloned()
        {
            let before = left + spent;
            let rounds = b.actors()[i].skill_rounds();
            if rounds >= before {
                b.spend_skill_ammo(i, rounds - before, None);
            } else {
                b.actor_mut(i).add_ammo(before - rounds);
            }
            for _ in 0..spent {
                b.spend_skill_ammo(i, 1, Some(&k));
            }
            if left == 0 {
                b.end_skill(i);
            }
        }
        false
    });
}

fn refresh_slow(b: &mut Battle, target: usize, buff: &Buff) {
    let now = b.time();
    let a = b.actor_mut(target);
    let vals = &mut a.content_mut().get_or_default::<Slows>().0;
    vals.retain(|&(_, until)| until > now + 1e-9);
    if vals.is_empty() {
        a.remove(SLOW);
    } else {
        // template wang_stone2_s: MOVE_SPEED MULTIPLIER, so the values sum in movePct; the engine applies the 0.1 floor.
        let sum: f64 = vals.iter().map(|x| x.0).sum();
        if buff.mods()["movePct"].as_f64() != Some(sum) {
            let mut changed = Buff::new(SLOW, json!({"movePct":sum}));
            changed.seq = buff.seq;
            changed.source = buff.source;
            changed.ticker = buff.ticker;
            a.put(changed);
        }
    }
}

fn slow(b: &mut Battle, source: usize, target: usize, value: f64, duration: f64) {
    if value == 0. || duration <= 0. || !b.actors()[target].alive {
        return;
    }
    let until = b.time() + duration;
    let a = b.actor_mut(target);
    if a.buffs().iter().all(|f| f.key != SLOW) {
        let mut f = Buff::new(SLOW, json!({"movePct":0.}));
        f.source = Some(source);
        f.ticker = Some(BuffTicker {
            interval: 0.,
            acc: 0.,
            data: 0.,
            tick: refresh_slow,
        });
        a.put(f);
        a.content_mut().get_or_default::<Slows>().0.clear();
    }
    a.content_mut()
        .get_or_default::<Slows>()
        .0
        .push((value, until));
    if let Some(f) = a.buffs().iter().find(|f| f.key == SLOW).cloned() {
        refresh_slow(b, target, &f);
    }
}

fn dot_tick(b: &mut Battle, target: usize, buff: &Buff) {
    let Some(t) = buff.ticker else { return };
    let Some(&(flat, pct)) = b.actors()[target]
        .content()
        .get::<DotResist>()
        .and_then(|s| s.0.get(&buff.seq))
    else {
        return;
    };
    let mut hit = DamageEvent::legacy(None, DamageType::Arts, t.data, vec!["skill", "dot", DOT]);
    hit.credit = buff.source;
    hit.can_dodge = false;
    hit.is_skill = true;
    hit.res_ignore_flat = flat;
    hit.res_ignore_pct = pct;
    b.deal_damage(target, hit);
}

fn dot_expire(b: &mut Battle, target: usize, buff: &Buff) {
    b.actor_mut(target)
        .content_mut()
        .get_or_default::<DotResist>()
        .0
        .remove(&buff.seq);
}

fn fire(b: &mut Battle, owner: usize, n: Node, foes: Vec<usize>) {
    let Some(c) = b.actors()[owner].unit_config::<Wang>() else {
        return;
    };
    let source = n.actor.unwrap_or(owner);
    let (mode, scale, dur, mv, reach) = (c.skill, c.scale, c.duration, c.slow, c.line_reach);
    let pen = c.penetration * n.stacks as f64;
    let mul = 1. + c.stack_scale * n.stacks as f64;
    let a = &b.actors()[owner];
    let amount = a.attack() * scale;
    if mode == 0 {
        let mut foes = foes;
        b.sort_enemy_targets(source, &mut foes, None);
        let Some(j) = foes.first().copied() else {
            return;
        };
        let amount = amount * mul * a.mul(Attr::DmgDealtMul) * a.mul(Attr::ArtsDealtMul);
        let pen = (pen + a.add(Attr::ResIgnoreFlat), a.add(Attr::ResIgnorePct));
        b.status(owner, j, Status::Sluggish, dur);
        if amount > 0. && dur > 0. {
            let mut f = Buff::new(DOT, Value::Null);
            f.source = Some(owner);
            f.left = dur;
            f.independent_limit = Some(999);
            f.ticker = Some(BuffTicker {
                interval: 1.,
                acc: 0.,
                data: amount,
                tick: dot_tick,
            });
            f.on_expire = Some(dot_expire);
            let a = b.actor_mut(j);
            let seq = a.assign_buff_seq(&mut f);
            a.content_mut()
                .get_or_default::<DotResist>()
                .0
                .insert(seq, pen);
            a.put(f);
        }
        return;
    }
    let foes = if mode == 1 {
        let (r, c) = n.tile;
        let mut line = Vec::new();
        for k in -reach..=reach {
            if n.horizontal {
                line.push((r, c + k));
            }
            if n.vertical && !(n.horizontal && k == 0) {
                line.push((r + k, c));
            }
        }
        b.enemies_on_tiles(&line, TileCoverage::Occupied, true)
    } else {
        foes
    };
    for j in foes {
        if !b.actors()[j].alive {
            continue;
        }
        let mut hit = DamageEvent::new(Some(source), DamageType::Arts, amount);
        hit.is_skill = true;
        hit.multiplier = mul;
        hit.res_ignore_flat = pen;
        hit.tags.extend(["skill", "wang:stone"]);
        b.deal_damage(j, hit);
        if mode == 1 {
            slow(b, owner, j, mv, dur);
        }
    }
}

fn on_tick(b: &mut Battle, owner: usize) {
    let Some(c) = b.actors()[owner].unit_config::<Wang>() else {
        return;
    };
    let stack_cap = c.stack_cap;
    let stack = c.stack_scale > 0. || c.penetration > 0.;
    let pick = c.area.clone();
    let nodes = change(b, owner, |b, w| {
        for n in &mut w.nodes {
            if let Some(i) = n.actor {
                n.tile = b.actors()[i].tile();
            }
        }
        let positions: Vec<_> = w.nodes.iter().map(|n| n.tile).collect();
        for n in &mut w.nodes {
            let (r, c) = n.tile;
            for (dr, dc) in [(0, 1), (1, 0)] {
                let tile = |k: i32| (r + dr * k, c + dc * k);
                let forward = (1..).take_while(|&k| positions.contains(&tile(k))).count();
                let back = (1..).take_while(|&k| positions.contains(&tile(-k))).count();
                let run = forward + back + 1;
                if run < 2 {
                    continue;
                }
                if dr == 0 {
                    n.horizontal = true;
                } else {
                    n.vertical = true;
                }
                if stack {
                    n.stacks = n.stacks.max(run.min(stack_cap));
                }
            }
        }
        w.nodes.clone()
    });
    for n in nodes {
        if !n.horizontal && !n.vertical {
            continue;
        }
        let (r, c) = n.tile;
        let tiles = pick.as_ref().map_or_else(
            || vec![n.tile],
            |g| g.iter().map(|[dr, dc]| (r + dr, c + dc)).collect(),
        );
        let foes = b.enemies_on_tiles(&tiles, TileCoverage::Occupied, true);
        if foes.is_empty() {
            continue;
        }
        fire(b, owner, n, foes);
        if let Some(i) = n.actor {
            b.withdraw_token(i);
        } else {
            change(b, owner, |_, w| w.nodes.retain(|x| x.seq != n.seq));
        }
    }
}

fn update_stock_buff(b: &mut Battle, owner: usize) {
    let cap = b.actors()[owner].unit_config::<Wang>().unwrap().cap;
    let a = b.actor_mut(owner);
    let full = a.alive && !a.hidden && a.content().get::<Board>().is_some_and(|w| w.stock >= cap);
    if full && a.buffs().iter().all(|f| f.key != FULL) {
        let mut f = Buff::new(FULL, Value::Null);
        f.flags = json!({"noSp":true});
        a.put(f);
    } else if !full {
        a.remove(FULL);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_death.on(-10, false, |b, j| {
        if b.actors()[j].is_enemy() {
            let s = b.actor_mut(j).content_mut();
            if let Some(s) = s.get_mut::<Slows>() {
                s.0.clear();
            }
            if let Some(s) = s.get_mut::<DotResist>() {
                s.0.clear();
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, k| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Wang>() else {
            return;
        };
        let (stock, cap, follower_cap, ammo) = (
            c.gain,
            c.cap,
            c.follower_cap,
            if c.skill == 2 { k.ammo } else { 0 },
        );
        let origin = a.tile();
        change(b, i, |b, w| {
            let total = w.stock + stock;
            w.stock = total.min(cap);
            w.ammo = ammo;
            let open =
                follower_cap.saturating_sub(w.nodes.iter().filter(|n| n.actor.is_none()).count());
            let count = (total - w.stock).min(open);
            if ammo == 0 || count == 0 {
                return;
            }
            let tiles: Vec<_> = b.range_tiles_of(i).collect();
            let mut foes = b.enemies_on_tiles(&tiles, TileCoverage::Collider, true);
            b.sort_enemy_targets(i, &mut foes, None);
            let mut out: Vec<_> = tiles
                .into_iter()
                .filter_map(|p| {
                    let cls = available(b, w, p)?;
                    let target = foes
                        .iter()
                        .position(|&j| b.actors()[j].body_tile_reach(p) == 0);
                    let distance = (p.0 - origin.0).abs().max((p.1 - origin.1).abs());
                    Some(((target.is_none(), cls, target.unwrap_or(0), distance, p), p))
                })
                .collect();
            out.sort_unstable();
            for (_, p) in out.into_iter().take(count) {
                add_node(w, p, None);
            }
        });
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Wang>() else {
            return;
        };
        let cap = c.cap;
        let w = b.actor_mut(i).content_mut().get_or_default::<Board>();
        w.stock = (w.stock + w.ammo).min(cap);
        w.ammo = 0;
    });
}

fn install_stone(b: &mut Battle, owner: usize) {
    let h = b.hooks_mut();
    h.on_deploy.on_owned(owner, 0, false, |b, j, initial| {
        if b.hook_owner() != Some(j) {
            return;
        }
        let a = &b.actors()[j];
        let Some(i) = a.summon_owner() else {
            return;
        };
        let Some(c) = b.actors()[i].unit_config::<Wang>() else {
            return;
        };
        let cap = c.follower_cap;
        let at = a.tile();
        change(b, i, |b, w| {
            w.stock = w.stock.saturating_sub(1);
            add_node(w, at, Some(j));
            if initial && b.actors()[i].alive {
                drop_followers(b, i, w, at, 1, cap);
            }
        });
    });
    h.on_death.on_owned(owner, -10, false, |b, j| {
        if b.hook_owner() != Some(j) {
            return;
        }
        let a = &b.actors()[j];
        let delay = a.unit_config::<Stone>().unwrap().0;
        let Some(i) = a.summon_owner() else {
            return;
        };
        let Some(c) = b.actors()[i].unit_config::<Wang>() else {
            return;
        };
        let cap = c.cap;
        change(b, i, |_, w| {
            w.nodes.retain(|n| n.actor != Some(j));
            w.stock = (w.stock + 1).min(cap);
        });
        schedule_return(b, i, j, delay);
    });
}

fn install_owned(b: &mut Battle, owner: usize) {
    let c = b.actors()[owner].unit_config::<Wang>().unwrap();
    let passive = c.skill != 2;
    let state = Board {
        stock: c.initial,
        ..Default::default()
    };
    b.actor_mut(owner).content_mut().insert(state);
    let h = b.hooks_mut();
    h.on_deploy.on_owned(owner, 50, false, |b, j, _| {
        if b.actors()[j].is_enemy() {
            return;
        }
        let i = b.hook_owner().unwrap();
        let at = b.actors()[j].tile();
        if let Some(w) = b.actor_mut(i).content_mut().get_mut::<Board>() {
            w.nodes.retain(|n| n.actor.is_some() || n.tile != at);
        }
    });
    h.on_tick.on_owned(owner, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        if b.actors()[i].alive && !b.actors()[i].hidden {
            on_tick(b, i);
        }
    });
    if passive {
        h.on_tick.on_owned(owner, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            update_stock_buff(b, i);
        });
    }
    h.on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            change(b, i, |_, w| w.nodes.retain(|n| n.actor.is_some()));
            b.withdraw_owned_devices(i);
        }
    });
}
