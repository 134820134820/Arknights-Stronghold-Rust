use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::TileCoverage;
use simcore_engine::engine::{AttackType, Attr, Battle, Buff, DamageEvent, StatusEvent};
use simcore_model::grid::Tile;
use std::collections::BTreeMap;

pub(super) const SKILLS: &[&str] = &["skchr_wang_1", "skchr_wang_2", "skchr_wang_3"];
const STONE: &str = "token_10064_wang_stone1";
const SIDES: [Tile; 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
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
    built_at: u32,
    armed_at: Option<u32>,
}
#[derive(Debug, Default)]
struct Board {
    seq: u32,
    /// Ordinary and skill followers use separate construction queues.
    building_until: [u32; 2],
    nodes: Vec<Node>,
}
#[derive(Debug, Default)]
struct Slows(Vec<Slowed>);
#[derive(Debug)]
struct Slowed {
    source: usize,
    value: f64,
    until: f64,
}
#[derive(Debug, Default)]
struct StoneDots(BTreeMap<u64, StoneDamage>);

#[derive(Clone, Copy, Debug)]
enum StoneDamage {
    Token { scale: f64, penetration: f64 },
    Derived { flat: f64, pct: f64 },
}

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
    u.kit_config = Some(std::sync::Arc::new(Wang {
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
        area: (skill == 2).then(|| X1.to_vec()),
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
    unit.kit_config = Some(std::sync::Arc::new(Stone(unit.stats.respawn_time.max(0.))));
    unit.install_owned_hooks = Some(install_stone);
    unit.terrain_immune = true;
    unit.profile.no_attack = true;
    unit.skill = None;
    unit.initial_token_flags
        .before
        .push(("trait:wangStone", json!({"untargetable":true})));
    Ok(true)
}

// Classifies the tile by its terrain alone; a temporary obstacle changes nothing. `can_stand` also tests
// obstacles, so for a blocked low tile the ranged-deployment test stands in for it.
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

fn add_node(board: &mut Board, tile: Tile, actor: Option<usize>, built_at: u32) {
    board.seq += 1;
    board.nodes.push(Node {
        seq: board.seq,
        tile,
        actor,
        built_at,
        ..Default::default()
    });
}

fn available(b: &Battle, board: &Board, tile: Tile) -> Option<u8> {
    if b.occupied_or_down(tile) || board.nodes.iter().any(|n| n.tile == tile)
        || b.ally_indices().any(|j| b.actors()[j].content().get::<Board>()
            .is_some_and(|other| other.nodes.iter().any(|n| n.tile == tile)))
    {
        return None;
    }
    tile_class(b, tile)
}

// Reserve the tile now, but only a completed follower participates in a line.
fn queue_follower(b: &Battle, board: &mut Board, tile: Tile, in_skill: bool) {
    let until = &mut board.building_until[in_skill as usize];
    *until = (*until).max(b.tick + BUILD_DELAY) + b.frame().wait(BUILD_CAST) + 1;
    let built_at = *until;
    add_node(board, tile, None, built_at);
}

fn drop_followers(
    b: &Battle,
    owner: usize,
    board: &mut Board,
    at: Tile,
    mut n: usize,
    cap: usize,
    in_skill: bool,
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
        queue_follower(b, board, p, in_skill);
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

fn can_deploy_stone(b: &Battle, token: usize, tile: (i32, i32)) -> bool {
    let Some(owner) = b.actors()[token].summon_owner() else { return false };
    let Some(c) = b.actors()[owner].unit_config::<Wang>() else { return false };
    let active = c.skill == 2 && b.actors()[owner].active;
    tile_class(b, tile).is_some()
        && (!b.walk_enemy_on(tile) || active && b.range_tiles_of(owner).any(|p| p == tile))
}

/// The wait before a stone's first follower, then one cast after another.
const BUILD_DELAY: u32 = 2;
const BUILD_CAST: f32 = 0.25;
/// The followers a stone adds for rounds during S3.
const EXTRA_FOLLOWERS: usize = 3;

/// Every stone brings one free follower. In S3's range up to three more follow, a round each;
/// the skill ends once the last of them is cast.
fn deploy_followers(b: &mut Battle, owner: usize, tile: (i32, i32), cap: usize, in_skill: bool) {
    let rounds = if in_skill { b.actors()[owner].skill_rounds() } else { 0 };
    let count = 1 + EXTRA_FOLLOWERS.min(rounds);
    let now = b.tick;
    let (spent, until) = change(b, owner, |b, board| {
        let placed = drop_followers(b, owner, board, tile, count, cap, in_skill);
        (placed.saturating_sub(1), board.building_until[in_skill as usize])
    });
    if spent > 0 && let Some(k) = b.actors()[owner].skill_definition().cloned() {
        for _ in 0..spent {
            b.spend_skill_ammo(owner, 1, Some(&k));
        }
        if spent == rounds {
            b.close_after_last_round(owner, until - now);
        }
    }
}

/// With no stone left in hand and no follower to build, the rounds
/// left come back as stones and the skill ends on its next tick.
fn discard_rounds(b: &mut Battle, owner: usize) {
    let a = &b.actors()[owner];
    let rounds = a.skill_rounds();
    if !a.active || rounds == 0 || b.summon_stock(owner) >= 1. {
        return;
    }
    if a.content().get::<Board>().is_some_and(|w| b.tick < w.building_until[1]) {
        return;
    }
    b.recharge_devices(owner, rounds as f64);
    b.drain_skill_ammo(owner, rounds);
}

fn refresh_slow(b: &mut Battle, target: usize, buff: &Buff) {
    let now = b.time();
    let a = b.actor_mut(target);
    let vals = &mut a.content_mut().get_or_default::<Slows>().0;
    vals.retain(|s| s.until > now + 1e-9);
    if vals.is_empty() {
        a.remove(SLOW);
    } else {
        // Movement-speed percentages from the stones add together. The minimum resulting speed is 0.1.
        let sum: f64 = vals.iter().map(|s| s.value).sum();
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
        f.ticker = Some(Cadence::each_frame().ticker(0., refresh_slow));
        a.put(f);
        // The applications belong to the buff: when it was lost (an enemy's rebirth clears its buffs), the new one
        // starts empty.
        a.content_mut().get_or_default::<Slows>().0.clear();
    }
    a.content_mut()
        .get_or_default::<Slows>()
        .0
        .push(Slowed { source, value, until });
    if let Some(f) = a.buffs().iter().find(|f| f.key == SLOW).cloned() {
        refresh_slow(b, target, &f);
    }
}

fn dot_tick(b: &mut Battle, target: usize, buff: &Buff) {
    let Some(t) = buff.ticker else { return };
    let Some(&damage) = b.actors()[target]
        .content()
        .get::<StoneDots>()
        .and_then(|s| s.0.get(&buff.seq))
    else {
        return;
    };
    let (amount, flat, pct) = match damage {
        StoneDamage::Token { scale, penetration } => {
            let Some(owner) = buff.source else { return };
            let a = &b.actors()[owner];
            (
                a.attack() * scale * a.mul(Attr::DmgDealtMul) * a.mul(Attr::ArtsDealtMul),
                penetration + a.add(Attr::ResIgnoreFlat),
                a.add(Attr::ResIgnorePct),
            )
        }
        StoneDamage::Derived { flat, pct } => (t.data, flat, pct),
    };
    let mut hit = DamageEvent::classified_sourceless(
        DamageType::Arts, amount, buff.source, buff.source,
        DamagePath::NotApplicable,
        AttackType::Buff,
    );
    hit.tags = vec!["skill", "dot", DOT];
    hit.is_skill = true;
    hit.res_ignore_flat = flat;
    hit.res_ignore_pct = pct;
    b.deal_damage(target, hit);
}

fn dot_expire(b: &mut Battle, target: usize, buff: &Buff) {
    b.actor_mut(target)
        .content_mut()
        .get_or_default::<StoneDots>()
        .0
        .remove(&buff.seq);
}

fn clear_marks(b: &mut Battle, owner: usize, target: usize) {
    b.end_status(target, Status::Sluggish, owner);
    let a = b.actor_mut(target);
    let ours = |f: &&Buff| f.key == DOT && f.source == Some(owner);
    for seq in a.buffs().iter().filter(ours).map(|f| f.seq).collect::<Vec<_>>() {
        a.remove_by_seq(seq);
        a.content_mut().get_or_default::<StoneDots>().0.remove(&seq);
    }
    if let Some(slows) = a.content_mut().get_mut::<Slows>() {
        slows.0.retain(|s| s.source != owner);
    }
    if let Some(f) = a.buffs().iter().find(|f| f.key == SLOW).cloned() {
        refresh_slow(b, target, &f);
    }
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
        let damage = if n.actor.is_some() {
            StoneDamage::Token { scale: scale * mul, penetration: pen }
        } else {
            StoneDamage::Derived {
                flat: pen + a.add(Attr::ResIgnoreFlat),
                pct: a.add(Attr::ResIgnorePct),
            }
        };
        b.apply_status(Some(owner), j, StatusEvent::own(Status::Sluggish, dur));
        if amount > 0. && dur > 0. {
            let mut f = Buff::new(DOT, Value::Null);
            f.source = Some(owner);
            f.left = dur;
            f.independent_limit = Some(999);
            f.ticker = Some((if n.actor.is_some() { Cadence::immediate(1.) } else { Cadence::delayed(1.) }).ticker(amount, dot_tick));
            f.on_expire = Some(dot_expire);
            let a = b.actor_mut(j);
            let seq = a.assign_buff_seq(&mut f);
            a.content_mut()
                .get_or_default::<StoneDots>()
                .0
                .insert(seq, damage);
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
        b.enemies_on_tiles(&line, TileCoverage::Collider, true)
    } else {
        foes
    };
    for j in foes {
        if !b.actors()[j].alive {
            continue;
        }
        let mut hit = DamageEvent::classified(
            Some(source), DamageType::Arts, amount,
            DamagePath::NotApplicable,
            AttackType::Buff,
        );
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

fn link_stones(b: &mut Battle, owner: usize) {
    let Some(c) = b.actors()[owner].unit_config::<Wang>() else {
        return;
    };
    let stack_cap = c.stack_cap;
    let stack = c.stack_scale > 0. || c.penetration > 0.;
    let skill = c.skill;
    change(b, owner, |b, w| {
        if w.nodes.is_empty() {
            return;
        }
        for n in &mut w.nodes {
            if let Some(i) = n.actor {
                n.tile = b.actors()[i].tile();
            }
        }
        let mut positions: Vec<_> = w.nodes.iter().filter(|n| n.built_at <= b.tick).map(|n| n.tile).collect();
        for j in b.ally_indices() {
            let other = &b.actors()[j];
            if j != owner && other.alive && !other.hidden
                && other.unit_config::<Wang>().is_some_and(|c| c.skill == skill)
                && let Some(board) = other.content().get::<Board>()
            {
                positions.extend(board.nodes.iter().filter(|n| n.built_at <= b.tick).map(|n| {
                    n.actor.map_or(n.tile, |k| b.actors()[k].tile())
                }));
            }
        }
        for n in w.nodes.iter_mut().filter(|n| n.built_at <= b.tick) {
            let (r, c) = n.tile;
            for (dr, dc) in [(0, 1), (1, 0)] {
                let tile = |k: i32| (r + dr * k, c + dc * k);
                let forward = (1..).take_while(|&k| positions.contains(&tile(k))).count();
                let back = (1..).take_while(|&k| positions.contains(&tile(-k))).count();
                let run = forward + back + 1;
                if run < 2 {
                    continue;
                }
                let delay = if n.actor.is_some() { 10 } else { 12 };
                n.armed_at.get_or_insert(b.tick + delay);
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
    });
}

fn on_tick(b: &mut Battle, owner: usize) {
    let a = &b.actors()[owner];
    let Some(board) = a.content().get::<Board>() else { return };
    let pick = a.unit_config::<Wang>().unwrap().area.clone();
    for n in board.nodes.clone() {
        if n.armed_at.is_none_or(|at| b.tick < at) {
            continue;
        }
        let (r, c) = n.tile;
        let tiles = pick.as_ref().map_or_else(
            || vec![n.tile],
            |g| g.iter().map(|[dr, dc]| (r + dr, c + dc)).collect(),
        );
        let mut foes = b.enemies_on_tiles(&tiles, TileCoverage::Collider, true);
        if pick.is_none() {
            foes.retain(|&j| b.actors()[j].tile() == n.tile);
        }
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
    let full = b.summon_stock(owner) >= cap as f64;
    let a = b.actor_mut(owner);
    let full = a.alive && !a.hidden && full;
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
            if let Some(s) = s.get_mut::<StoneDots>() {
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
        let overflow = (b.summon_stock(i) as usize + stock).saturating_sub(cap);
        b.recharge_devices(i, stock as f64);
        change(b, i, |b, w| {
            let open =
                follower_cap.saturating_sub(w.nodes.iter().filter(|n| n.actor.is_none()).count());
            let count = overflow.min(open);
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
            let built_at = b.tick + b.frame().wait(BUILD_CAST) + 1;
            for (_, p) in out.into_iter().take(count) {
                add_node(w, p, None, built_at);
            }
        });
    });
}

fn install_stone(b: &mut Battle, owner: usize) {
    b.set_summon_deployment_condition(owner, can_deploy_stone);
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
        let active_skill = c.skill == 2;
        let at = a.tile();
        change(b, i, |b, w| {
            w.nodes.retain(|n| n.actor.is_some() || n.tile != at);
            add_node(w, at, Some(j), b.tick);
            if initial && b.actors()[i].alive {
                drop_followers(b, i, w, at, 1, cap, false);
            }
        });
        if !initial {
            let in_skill = active_skill && b.actors()[i].active && b.range_tiles_of(i).any(|p| p == at);
            deploy_followers(b, i, at, cap, in_skill);
        }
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
        change(b, i, |_, w| w.nodes.retain(|n| n.actor != Some(j)));
        b.recharge_devices(i, 1.);
        b.respawn_hand_token_after(j, delay);
    });
}

fn install_owned(b: &mut Battle, owner: usize) {
    let c = b.actors()[owner].unit_config::<Wang>().unwrap();
    let passive = c.skill != 2;
    b.actor_mut(owner).content_mut().insert(Board::default());
    let h = b.hooks_mut();
    h.on_deploy.on_owned(owner, 50, false, |b, j, _| {
        if b.actors()[j].is_enemy() {
            return;
        }
        let i = b.hook_owner().unwrap();
        if i == j {
            let c = b.actors()[i].unit_config::<Wang>().unwrap();
            b.set_device_stock(i, c.cap as f64, c.initial as f64);
        }
        let at = b.actors()[j].tile();
        if let Some(w) = b.actor_mut(i).content_mut().get_mut::<Board>() {
            w.nodes.retain(|n| n.actor.is_some() || n.tile != at);
        }
    });
    h.on_tick.on_owned(owner, 1, false, |b, _| {
        let i = b.hook_owner().unwrap();
        if b.actors()[i].alive && !b.actors()[i].hidden {
            link_stones(b, i);
        }
    });
    h.on_tick.on_owned(owner, 0, false, move |b, _| {
        let i = b.hook_owner().unwrap();
        if b.actors()[i].alive && !b.actors()[i].hidden {
            on_tick(b, i);
            if !passive {
                discard_rounds(b, i);
            }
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
            change(b, i, |_, w| {
                w.nodes.retain(|n| n.actor.is_some());
                w.building_until = [0; 2];
            });
            b.withdraw_owned_devices(i);
            for j in 0..b.actors().len() {
                clear_marks(b, i, j);
            }
        }
    });
}
