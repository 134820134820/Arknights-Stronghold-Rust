use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{
    Actor, AttackType, Attr, Battle, Buff, DamageEvent, Flag, HealOptions, PushDirection,
    StatusEvent,
};
use simcore_model::{grid::Tile, math::hypot};
use std::collections::BTreeMap;

const ICE: &str = "token_10058_sbell2_icetgt";
const DOT: &str = "sbell2:dot";
const PLUS: [Tile; 5] = [(0, 0), (1, 0), (0, -1), (0, 1), (-1, 0)];
pub(super) const SKILLS: &[&str] = &["skchr_sbell2_1", "skchr_sbell2_2", "skchr_sbell2_3"];

#[derive(Copy, Clone, Debug)]
struct Config {
    kind: u8,
    max: i32,
    first: bool,
    interval: f64,
    active_interval: f64,
    slow: f64,
    damage: f64,
    cold: f64,
    self_freeze: f64,
    freeze: f64,
    revive: f64,
    module: f64,
    module_cap: f64,
    force: f64,
    forward: i32,
    scale: f64,
    skill_cold: f64,
    spread: i32,
    dot: f64,
    lure: f64,
}
#[derive(Default, Debug)]
struct Snow {
    tiles: BTreeMap<Tile, i32>,
    /// When each tile was first covered.
    since: BTreeMap<Tile, f64>,
    acc: Beat,
    skill_acc: Beat,
    spread: Option<i32>,
    forward_left: i32,
    forward_time: Beat,
    propagated: Vec<Tile>,
    blessed: bool,
}

/// Only the first snow on a tile damages and slows an enemy and wears away under it.
#[derive(Copy, Clone, Debug)]
struct Underfoot {
    tile: Tile,
    by: Option<(usize, u32)>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"][0]["bb"];
    let blessing = &d["namedTalents"][1]["bb"];
    let m = &d["moduleTalents"];
    let bb = &d["skill"]["bb"];
    let interval = n(t, "interval", 5.5);
    let kind = if s.id == SKILLS[0] {
        s.kind = instant_kind(s.charges);
        1
    } else if s.id == SKILLS[1] {
        s.kind = SkillKind::Toggle;
        s.attack.attack_scale = Some(n(bb, "attack@atk_scale_s2", 1.));
        2
    } else {
        attack_bonus(s, bb);
        push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.));
        push_mod(
            &mut s.mods,
            "resIgnoreFlat",
            n(bb, "magic_resist_penetrate_fixed", 0.),
        );
        s.range = grid(&d["skill"]["rangeGrid"]).filter(|g| !g.is_empty());
        s.attack.attack_scale = Some(n(bb, "attack@atk_scale_s3", 1.));
        3
    };
    u.install_owned_hooks = Some(install_sbell);
    u.kit_config = Some(std::sync::Arc::new(Config {
        kind,
        max: n(t, "max_cast_cnt", 5.).floor().max(1.) as i32,
        first: n(t, "first_snow", 0.) > 0.,
        interval,
        active_interval: n(bb, "interval", interval),
        slow: n(t, "move_speed", 0.),
        damage: n(t, "talent_magic_scale", 0.),
        cold: n(blessing, "cold", 0.),
        self_freeze: n(blessing, "freeze", 0.),
        freeze: n(blessing, "c2e_freeze", 0.),
        revive: n(blessing, "hp_ratio", 1.),
        module: n(m, "damage_scale", 0.),
        module_cap: n(m, "max_valid_stack_cnt", 5.).floor().max(1.),
        force: n(bb, "force", 0.),
        forward: n(bb, "trig_cnt", 5.).floor() as i32,
        scale: n(bb, "atk_scale", 1.),
        skill_cold: if kind == 2 {
            n(bb, "talent@cold", 0.)
        } else {
            n(bb, "cold", 0.)
        },
        spread: n(bb, "talent@max_cast_tile_count", 20.).floor() as i32,
        dot: n(bb, "talent@s2_magic_scale", 0.),
        lure: n(bb, "attract_time", 0.),
    }));
    u.init_actor_state = Some(|s| s.insert(Snow::default()));
    u.board_token = Some(|_, u, _| {
        if u.id != ICE {
            return Ok(false);
        }
        u.profile.no_attack = true;
        Ok(true)
    });
    Ok(())
}

fn snow(b: &mut Battle, i: usize) -> &mut Snow {
    b.actor_mut(i).content_mut().get_or_default::<Snow>()
}
fn ice(b: &Battle, i: usize) -> Option<usize> {
    b.actors()
        .iter()
        .position(|a| a.alive && a.key() == ICE && a.summon_owner() == Some(i))
}

// Freeze a goal tile by placing an inert ice summon on it, one at a time.
fn freeze_tile(b: &mut Battle, i: usize, p: Tile) -> bool {
    if !b.battlefield().is_goal(p) || ice(b, i).is_some() || b.reserved(p, None) {
        return false;
    }
    if b.spawn_kit_token(i, ICE, p, |u, _| u.profile.no_attack = true)
        .is_none()
    {
        return false;
    }
    snow(b, i).tiles.remove(&p);
    true
}

fn add_snow(b: &mut Battle, i: usize, p: Tile, c: Config) -> bool {
    if !b.battlefield().ground_terrain(p) || ice(b, i).is_some_and(|j| b.actors()[j].tile() == p) {
        return false;
    }
    let now = b.time();
    let field = snow(b, i);
    let cur = field.tiles.get(&p).copied().unwrap_or(0);
    if cur >= c.max {
        return false;
    }
    field.tiles.insert(p, cur + 1);
    if cur == 0 {
        field.since.insert(p, now);
        for j in 0..b.actors().len() {
            let e = &b.actors()[j];
            if e.is_enemy() && e.alive && !e.hidden && e.tile() == p {
                step(b, j);
                if treads(b, j).is_none() {
                    enter(b, j, p);
                }
            }
        }
    }
    true
}

fn nearest_first((r, c): Tile, tiles: BTreeMap<Tile, i32>) -> Vec<(Tile, i32)> {
    let mut tiles: Vec<_> = tiles.into_iter().collect();
    tiles.sort_by_key(|&((y, x), _)| (y - r).abs() + (x - c).abs());
    tiles
}

// Each pulse expands from a single snapshot. Only new tiles outside attack range consume slots.
fn spread_outward(b: &mut Battle, i: usize, c: Config, range: &[Tile], limit: i32) {
    let field = snow(b, i);
    let mut left = limit - field.tiles.keys().filter(|p| !range.contains(p)).count() as i32;
    let mut contributions = BTreeMap::<Tile, i32>::new();
    for (&(r, col), &layers) in &field.tiles {
        if layers >= c.max {
            for &(dr, dc) in &PLUS[1..] {
                *contributions.entry((r + dr, col + dc)).or_default() += 1;
            }
        }
    }
    for (p, count) in nearest_first(b.actors()[i].tile(), contributions) {
        let new_outside = !range.contains(&p) && !snow(b, i).tiles.contains_key(&p);
        if new_outside && left <= 0 {
            continue;
        }
        for layer in 0..count {
            if !add_snow(b, i, p, c) {
                break;
            }
            if layer == 0 && new_outside {
                left -= 1;
            }
        }
    }
}

fn lay(b: &mut Battle, i: usize, c: Config) {
    let range = b.range_tiles_of(i).collect::<Vec<_>>();
    if let Some(limit) = snow(b, i).spread {
        spread_outward(b, i, c, &range, limit);
        let full: Vec<_> = snow(b, i).tiles.iter()
            .filter_map(|(&p, &n)| (n >= c.max).then_some(p))
            .collect();
        for p in full {
            freeze_tile(b, i, p);
        }
    }
    for p in range {
        add_snow(b, i, p, c);
    }
}

fn damage(
    b: &mut Battle,
    i: usize,
    j: usize,
    scale: f64,
    attack_type: AttackType,
    skill: bool,
    tags: &[&'static str],
    path: DamagePath,
) {
    let mut d = DamageEvent::classified(
        Some(i), DamageType::Arts, b.actors()[i].s.atk * scale,
        path,
        attack_type,
    );
    d.is_skill = skill;
    d.tags.extend_from_slice(tags);
    b.deal_damage(j, d);
}

/// Snow slows an enemy by its layers while she is up and it stands on it.
fn hold_snow(b: &mut Battle, i: usize, c: Config) {
    if c.slow == 0. && c.dot <= 0. {
        return;
    }
    let all = 0..b.actors().len();
    let layers = |b: &Battle, j: usize| {
        let e = &b.actors()[j];
        if !e.is_enemy() || !e.alive || e.hidden || !snowed(e) || treads(b, j) != Some(i) {
            return None;
        }
        b.actors()[i].content().get::<Snow>()?.tiles.get(&e.tile()).copied()
    };
    if c.kind == 2 && c.dot > 0. {
        b.lease_aura(all.clone(), DOT, Some(DOT), Some(i), |b, j| layers(b, j).is_some(), || {
            let mut buff = Buff::new(DOT, Value::Null);
            buff.source = Some(i);
            buff.ticker = Some(Cadence::delayed(1.).ticker(c.dot, |b, j, buff| {
                if let (Some(i), Some(clock)) = (buff.source, buff.ticker)
                    && b.actors()[i].is_alive() && b.actors()[i].active
                {
                    damage(b, i, j, clock.data, AttackType::Buff, true, &["skill", "snow"], DamagePath::NotApplicable);
                }
            }));
            buff
        });
    }
    b.lease_strongest_by(
        all,
        "sbell2:snow",
        i,
        |b, j| layers(b, j).map(f64::from),
        |_, _, layers| serde_json::json!({"moveMul": (1. + c.slow * layers).max(0.)}),
    );
}

fn snowed(e: &Actor) -> bool {
    !e.is_flying() && !e.flag(Flag::Untargetable) && !e.flag(Flag::Invulnerable) && !e.stealthed()
}

/// Whose snow enemy `j` treads.
fn treads(b: &Battle, j: usize) -> Option<usize> {
    let (i, deployment) = b.actors()[j].content().get::<Underfoot>()?.by?;
    let a = &b.actors()[i];
    (a.alive && !a.hidden && a.deployment() == deployment).then_some(i)
}

fn step(b: &mut Battle, j: usize) {
    let to = b.actors()[j].tile();
    let from = b.actors()[j].content().get::<Underfoot>().map(|u| u.tile);
    if from == Some(to) {
        return;
    }
    if let Some(q) = from
        && let Some(i) = treads(b, j)
        && snowed(&b.actors()[j])
        && snow(b, i).tiles.remove(&q).is_some()
        && snow(b, i).spread.is_some()
    {
        let cold = b.actors()[i].unit_config::<Config>().unwrap().skill_cold;
        if cold > 0. {
            b.apply_status(Some(i), j, StatusEvent::new(Status::Cold, cold));
        }
    }
    b.actor_mut(j).remove(DOT);
    enter(b, j, to);
}

fn enter(b: &mut Battle, j: usize, to: Tile) {
    let covered = |(i, a): (usize, &Actor)| {
        let field = a.content().get::<Snow>().filter(|s| s.tiles.contains_key(&to))?;
        (a.alive && !a.hidden).then(|| (i, a.deployment(), field.since[&to]))
    };
    let first = b.actors().iter().enumerate().filter_map(covered).min_by(|x, y| x.2.total_cmp(&y.2));
    let by = first.map(|(i, deployment, _)| (i, deployment));
    b.actor_mut(j).content_mut().insert(Underfoot { tile: to, by });
    let Some((i, _)) = by else { return };
    let scale = b.actors()[i].unit_config::<Config>().unwrap().damage;
    if scale > 0. && b.actors()[j].alive && snowed(&b.actors()[j]) {
        damage(b, i, j, scale, AttackType::Normal, false, &["talent", "snow"], DamagePath::NotApplicable);
    }
}

fn snow_tick(b: &mut Battle, i: usize, c: Config) {
    let dt = b.dt();
    // The S3 override suspends the normal trigger without consuming its progress.
    let skill = c.kind == 3 && b.actors()[i].active;
    let field = snow(b, i);
    if field.forward_left > 0 {
        if field.forward_time.advance(dt, Cadence::delayed(0.25)) {
            field.forward_left -= 1;
            snow_forward(b, i, c);
        }
    }
    let field = snow(b, i);
    let (acc, interval) = if skill {
        (&mut field.skill_acc, c.active_interval)
    } else {
        (&mut field.acc, c.interval)
    };
    if acc.advance(dt, Cadence::delayed(interval)) {
        lay(b, i, c);
    }
    if snow(b, i).tiles.is_empty() {
        return;
    }
    for j in 0.. {
        let Some(e) = b.actors().get(j) else { break };
        if !e.is_enemy() || !e.alive || e.hidden {
            continue;
        }
        step(b, j);
    }
}

fn lure_goal(b: &mut Battle, i: usize, j: usize) -> Option<Tile> {
    let (r, c) = b.actors()[i].tile();
    let (x, y) = b.actors()[j].position();
    let mut ties = vec![];
    let mut best = f64::INFINITY;
    for (dr, dc) in PLUS {
        let p = (r + dr, c + dc);
        if !b.battlefield().ground_passable(p) {
            continue;
        }
        let d = hypot(x - p.1 as f64, y - p.0 as f64);
        if d < best - 1e-9 {
            best = d;
            ties.clear();
            ties.push(p);
        } else if (d - best).abs() <= 1e-9 {
            ties.push(p);
        }
    }
    if ties.len() > 1 {
        Some(ties[(b.rng_draw() * ties.len() as f64) as usize])
    } else {
        ties.pop()
    }
}

// S1 takes its targets, strikes and pushes when the spell lands; the snow ahead of her is there from
// the cast's start.
fn frost_nova(b: &mut Battle, i: usize, c: Config) {
    for j in b.range_targets_in_index_order(i, false) {
        if c.skill_cold > 0. {
            b.apply_status(Some(i), j, StatusEvent::new(Status::Cold, c.skill_cold));
        }
        if !b.actors()[j].is_flying() {
            b.push_enemy(i, j, c.force, PushDirection::FixedFacing, false);
        }
        damage(b, i, j, c.scale, AttackType::Normal, true, &["skill"], DamagePath::Melee);
    }
}

fn snow_forward(b: &mut Battle, i: usize, c: Config) {
    let a = &b.actors()[i];
    let (r, col) = a.tile();
    let (fr, fc) = a.front_tile();
    let range = b.range_tiles_of(i).collect::<Vec<_>>();
    let field = snow(b, i);
    let wave: Vec<_> = field.tiles.iter()
        .filter(|(p, _)| range.contains(p) || field.propagated.contains(p))
        .map(|(&(y, x), &n)| ((y + fr - r, x + fc - col), n))
        .collect();
    for (p, layers) in wave {
        let cur = snow(b, i).tiles.get(&p).copied().unwrap_or(0);
        for _ in cur..layers {
            if !add_snow(b, i, p, c) {
                break;
            }
        }
        let field = snow(b, i);
        if field.tiles.contains_key(&p) && !field.propagated.contains(&p) {
            field.propagated.push(p);
        }
    }
}

// S3 start: lure every enemy in range, fliers and leaders included, unless it is immune to luring.
fn lure(b: &mut Battle, i: usize, c: Config) {
    for j in b.range_targets_in_index_order(i, false) {
        if let Some(p) = lure_goal(b, i, j) {
            let mut e = StatusEvent::new(Status::Attract, c.lure);
            e.point = Some(p);
            b.apply_status(Some(i), j, e);
        }
    }
}

fn install_sbell(b: &mut Battle, unit: usize) {
    let c = *b.actors()[unit].unit_config::<Config>().unwrap();
    let h = b.hooks_mut();
    h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = *b.actors()[i].unit_config::<Config>().unwrap();
        let s = snow(b, i);
        *s = Snow::default();
        if c.first {
            lay(b, i, c);
        }
    });
    h.on_tick.on_owned(unit, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        let c = *a.unit_config::<Config>().unwrap();
        if a.alive && !a.hidden {
            snow_tick(b, i, c);
        }
        hold_snow(b, i, c);
    });
    h.on_damage_landing.to_unit(unit, 0, false, |b, i, d, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = *b.actors()[i].unit_config::<Config>().unwrap();
        if c.cold > 0. {
            if let Some(j) = d.source.filter(|&j| {
                let e = &b.actors()[j];
                e.is_enemy()
                    && e.alive
                    && !e.flag(Flag::Untargetable)
                    && !e.flag(Flag::Invulnerable)
                    && !e.stealthed()
            }) {
                b.apply_status(Some(i), j, StatusEvent::new(Status::Cold, c.cold));
            }
        }
    });
    h.on_fatal
        .on_owned(unit, fatal_order::TALENT, false, |b, i, _, _, outcome| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let c = *b.actors()[i].unit_config::<Config>().unwrap();
            if !outcome.is_lethal() || snow(b, i).blessed {
                return;
            }
            outcome.hold();
            snow(b, i).blessed = true;
            b.actor_mut(i).set_current_hp(1.);
            let hp = b.actors()[i].max_hp() * c.revive;
            b.heal_with_options(i, i, hp, HealOptions {
                ignore_heal_free: true,
                ..HealOptions::SELF
            });
            if c.self_freeze > 0. {
                let mut e = StatusEvent::new(Status::Freeze, c.self_freeze);
                e.force = true;
                b.apply_status(Some(i), i, e);
            }
            if c.freeze > 0. {
                for j in b.range_targets_in_index_order(i, false) {
                    b.apply_status(Some(i), j, StatusEvent::own(Status::Freeze, c.freeze));
                }
            }
        });
    h.on_skill_open.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            let c = *b.actors()[i].unit_config::<Config>().unwrap();
            match c.kind {
                1 => {
                    let field = snow(b, i);
                    field.forward_left = c.forward;
                    field.forward_time.reset();
                    field.propagated.clear();
                }
                2 => snow(b, i).spread = Some(c.spread),
                3 => {
                    snow(b, i).skill_acc.reset();
                    if c.lure > 0. {
                        lure(b, i, c);
                    }
                }
                _ => {}
            }
        }
    });
    h.on_skill_spell.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            let c = *b.actors()[i].unit_config::<Config>().unwrap();
            if c.kind == 1 {
                frost_nova(b, i, c);
            }
        }
    });
    if c.kind == 3 {
        h.on_before_skill_cleanup.on_owned(unit, 0, false, |b, i| {
            if b.hook_owner() == Some(i) {
                for j in 0..b.actors().len() {
                    b.end_status(j, Status::Attract, i);
                }
            }
        });
    }
    if c.kind == 2 {
        h.on_skill_end.on_owned(unit, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                snow(b, i).spread = None;
                if let Some(j) = ice(b, i) {
                    b.withdraw_token(j);
                }
            }
        });
    }
    if c.module > 0. {
        let i = unit;
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let up = b.actors()[i].alive && !b.actors()[i].hidden;
            let n = if up { b.range_targets_in_index_order(i, false).len() as f64 } else { 0. };
            let mul = 1. + c.module * n.min(c.module_cap);
            b.hold_stats(i, "sbell2:heart", (n > 0.).then(|| [(Attr::DmgDealtMul, mul)]));
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn outer_slots_go_to_the_nearest_tiles_first() {
        let tiles = [((5, 9), 1), ((8, 4), 1), ((9, 6), 2), ((9, 3), 1), ((10, 5), 1)];
        let order: Vec<_> = super::nearest_first((9, 5), tiles.into()).into_iter().map(|(p, _)| p).collect();
        assert_eq!(order, [(9, 6), (10, 5), (8, 4), (9, 3), (5, 9)]);
    }
}
