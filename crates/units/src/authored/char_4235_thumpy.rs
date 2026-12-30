use simcore_engine::engine::Cadence;
use simcore_engine::engine::Schedule;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, Battle, Buff, DamageEvent, Flag, PushDirection, TileCoverage,
};
use simcore_model::{combat::Status, grid::Tile};
use std::{collections::HashSet, rc::Rc};

pub(super) const SKILLS: &[&str] = &["skchr_thumpy_1", "skchr_thumpy_2", "skchr_thumpy_3"];
/// Trigger tiles of the larger-area skills, used only when the data names no trigger rule.
const GLUE_TRIGGER: &[[i32; 2]] = &[[0, 0], [0, 1], [1, 1], [-1, 1], [0, 2]];
const BELT_TRIGGER: &[[i32; 2]] = &[[0, 0], [0, 1], [0, 2], [0, 3], [0, 4]];
const FOAM_CONTACT: f64 = 12. / 30.;
const FOAM_SWITCH: f64 = 7. / 30.;
const SOLE: &str = "talent:thumpy:sole";
const BARRIER: &str = "talent:thumpy:barrier";
const BELT_BREAK: &str = "skill:thumpy:beltBreak";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Push,
    Glue,
    Belt,
}

#[derive(Clone, Copy, Debug)]
struct Kit {
    mode: Mode,
    force: f64,
    tiles: i32,
    scale: f64,
    interval: f64,
    slow: f64,
    rate: f64,
    mass: f64,
    taken: f64,
    dealt: f64,
    ratio: f64,
    dec: f64,
    rider: f64,
    break_def: f64,
    def: f64,
    atk: f64,
    shield: f64,
    stacks: usize,
    shield_cap: f64,
}

#[derive(Debug, Default)]
struct State {
    marks: HashSet<usize>,
    area: Option<Rc<Area>>,
    contact_age: f64,
    started: bool,
    gripping: bool,
    gripped: Vec<usize>,
    next: std::collections::BTreeMap<(usize, u32), Schedule>,
}

#[derive(Debug, Default)]
struct Area {
    tiles: Vec<Tile>,
    carry: Vec<Tile>,
    fwd: Tile,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let mode = match s.id.as_str() {
        "skchr_thumpy_1" => Mode::Push,
        "skchr_thumpy_2" => Mode::Glue,
        "skchr_thumpy_3" => Mode::Belt,
        _ => return Err("invalid Thumpy skill".into()),
    };
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    s.kind = SkillKind::Duration;
    if mode != Mode::Glue {
        s.attack.enabled = true;
        s.attack.hit_all_blocked = Some(true);
    }
    if mode != Mode::Push {
        s.ally_targets = Some(false);
        // the data's own auto-cast rule when it has one
        if s.rule != SkillTrigger::Official {
            s.rule = SkillTrigger::ActiveRange;
            s.trigger_range = Some(if mode == Mode::Glue { GLUE_TRIGGER } else { BELT_TRIGGER }.to_vec());
        }
    }
    for (key, bb_key) in [
        ("atkPct", "atk"),
        ("defPct", "def"),
        ("blockCnt", "block_cnt"),
    ] {
        let value = n(bb, bb_key, 0.);
        if value != 0. && (key != "blockCnt" || mode == Mode::Belt) {
            push_mod(&mut s.mods, key, value);
        }
    }
    if mode == Mode::Glue {
        u.install_owned_hooks = Some(|b, unit| {
            let k = cfg(b, unit).unwrap();
            b.hooks_mut().on_damage_landing.ally_element(
                unit, DamageType::Phys, "erosion", k.rider, "thumpy:glue",
                move |b, source, j, _| b.actors()[source].is_operator() && glued(b, unit, j),
            );
        });
    }
    u.kit_config = Some(std::sync::Arc::new(Kit {
        mode,
        force: n(bb, "attack@force", 0.),
        tiles: ((n(bb, "max_cnt", 5.) + 0.5).floor() as i32 - 1).max(0),
        scale: n(bb, "atk_scale", 0.),
        interval: n(bb, "interval", if mode == Mode::Glue { 0.7 } else { 1. }).max(0.05),
        slow: n(bb, "sluggish", 0.),
        rate: n(bb, "conveyor_speed", 0.) / 30. * 20., // Conveyor clip: 20 frames at 30 FPS.
        mass: n(bb, "mass_level", 4.),
        taken: n(t0, "ep_damage_scale", 1.),
        dealt: n(&d["traitBb"], "ep_damage_scale", 1.),
        ratio: n(t0, "ep_damage_ratio[trigger]", 0.),
        dec: n(t0, "duration_dec", 0.),
        rider: n(bb, "ep_damage_ratio[damage]", 0.),
        break_def: n(bb, "thumpy[ep_break_water].def", 0.),
        def: n(t1, "def", 0.),
        atk: n(t1, "atk", 0.),
        shield: n(t1, "shield_value", 0.),
        stacks: n(t1, "max_stack_cnt", 1.).floor().max(1.) as usize,
        shield_cap: n(t1, "scale", 3.),
    }));
    Ok(())
}

fn cfg(b: &Battle, unit: usize) -> Option<Kit> {
    b.actors()[unit].unit_config::<Kit>().copied()
}

fn front(a: &Actor) -> Tile {
    let p = a.tile();
    let f = a.front_tile();
    (f.0 - p.0, f.1 - p.1)
}

// Spread from the last sprayed tile that has not spread yet.
fn glue_tiles(b: &Battle, unit: usize, count: usize) -> Vec<Tile> {
    let actor = &b.actors()[unit];
    let home = actor.tile();
    let (fr, fc) = front(actor);
    let at = |(r, c): Tile| (home.0 + r * fc + c * fr, home.1 - r * fr + c * fc);
    let usable = |tile| b.battlefield().ground_passable(tile);
    let mut tiles = Vec::new();
    let mut spread = Vec::new();
    if usable(home) {
        tiles.push(home);
    }
    let spray = |offsets: &[Tile], tiles: &mut Vec<Tile>, spread: &mut Vec<(Tile, bool)>| {
        for &offset in offsets {
            let tile = at(offset);
            if spread.len() < count && usable(tile) && !tiles.contains(&tile) {
                tiles.push(tile);
                spread.push((offset, false));
            }
        }
    };
    if usable(at((0, 1))) {
        spray(&[(0, 1), (-1, 1), (1, 1), (0, 2)], &mut tiles, &mut spread);
    } else {
        spray(&[(1, 0), (-1, 0)], &mut tiles, &mut spread);
    }
    while spread.len() < count {
        let Some(((r, c), done)) = spread.iter_mut().rev().find(|entry| !entry.1) else {
            break;
        };
        *done = true;
        let (r, c) = (*r, *c);
        spray(
            &[(r - 1, c), (r + 1, c), (r, c + 1)],
            &mut tiles,
            &mut spread,
        );
    }
    tiles
}

/// The belt and the spreading foam give each entrant its own trigger and remove it on exit. Its first tick comes
/// at once. Refresh membership every tick.
fn due(b: &mut Battle, unit: usize, k: Kit, targets: &mut Vec<usize>) {
    let dt = b.dt();
    let now = b.time();
    let mut next = std::mem::take(&mut b.actor_mut(unit).content_mut().get_or_default::<State>().next);
    next.retain(|&(id, seq), _| targets.contains(&id) && b.actors()[id].deployment() == seq);
    targets.retain(|&id| {
        let key = (id, b.actors()[id].deployment());
        let origin = if k.mode == Mode::Glue { now - dt } else { now };
        next.entry(key).or_insert_with(|| Cadence::immediate(k.interval).starting(origin)).due(now)
    });
    b.actor_mut(unit).content_mut().get_or_default::<State>().next = next;
}

fn glued(b: &Battle, unit: usize, id: usize) -> bool {
    let e = &b.actors()[id];
    let Some(s) = b.actors()[unit].content().get::<State>() else { return false };
    s.gripping && e.blocker() == Some(unit)
        || s.started
            && !e.is_flying()
            && s.area.as_ref().is_some_and(|area| e.overlaps_tiles(&area.tiles, TileCoverage::Occupied))
}

/// Refresh the effects on all blocked enemies when the block list changes. Each effect triggers immediately.
fn regrip(b: &mut Battle, unit: usize, area: &Area, coverage: TileCoverage) {
    let mut held = b.actors()[unit].blocked_enemies().to_vec();
    held.retain(|&id| !b.actors()[id].overlaps_tiles(&area.tiles, coverage));
    let s = b.actor_mut(unit).content_mut().get_or_default::<State>();
    if s.gripped != held {
        s.next.retain(|(id, _), _| !held.contains(id));
        s.gripped = held;
    }
}

fn pulse(b: &mut Battle, unit: usize, k: Kit, area: &Area) {
    if k.mode == Mode::Glue {
        regrip(b, unit, area, TileCoverage::Occupied);
        let mut targets: Vec<_> = (0..b.actors().len())
            .filter(|&id| {
                let e = &b.actors()[id];
                e.is_enemy()
                    && e.alive
                    && !e.hidden
                    && !e.stealthed()
                    && !e.flag(Flag::Invulnerable)
                    && glued(b, unit, id)
            })
            .collect();
        due(b, unit, k, &mut targets);
        for id in targets {
            if !b.actors()[id].alive {
                continue;
            }
            b.status(unit, id, Status::Sluggish, k.slow);
            if b.actors()[id].alive {
                pulse_hit(b, unit, id, k, true);
            }
        }
    } else {
        regrip(b, unit, area, TileCoverage::Collider);
        let mut targets = b.enemies_on_tiles(&area.tiles, TileCoverage::Collider, false);
        for &id in b.actors()[unit].blocked_enemies() {
            let e = &b.actors()[id];
            if e.blocker() == Some(unit)
                && e.is_area_target()
                && !e.flag(Flag::Sleep)
                && !e.is_flying()
                && !targets.contains(&id)
            {
                targets.push(id);
            }
        }
        due(b, unit, k, &mut targets);
        for id in targets {
            pulse_hit(b, unit, id, k, false);
        }
    }
}

fn pulse_hit(b: &mut Battle, unit: usize, target: usize, k: Kit, glue: bool) {
    let mut hit = DamageEvent::classified(
        Some(unit),
        DamageType::Phys,
        b.actors()[unit].attack() * k.scale,
        DamagePath::NotApplicable,
        AttackType::Normal,
    );
    hit.is_skill = true;
    hit.ignore_select = glue;
    hit.tags = vec!["skill", if glue { "thumpy:glue" } else { "thumpy:belt" }];
    b.deal_damage(target, hit);
}

// carry: a belt moves the centre, even if the enemy is stealthed, after normal movement.
fn carry(b: &mut Battle, k: Kit, area: &Area) {
    let dt = b.dt();
    let step = k.rate * dt;
    if step <= 0. {
        return;
    }
    let (fr, fc) = (f64::from(area.fwd.0), f64::from(area.fwd.1));
    for id in 0..b.actors().len() {
        let e = &b.actors()[id];
        let tile_at = |x: f64, y: f64| ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32);
        let (x, y) = e.position();
        let tile = (y.round_ties_even() as i32, x.round_ties_even() as i32); // nearest tile
        if !e.is_enemy()
            || !e.alive
            || e.hidden
            || e.is_flying()
            || e.blocker().is_some()
            || e.flag(Flag::SelfBound)
            || e.mass() > k.mass
            || !area.carry.contains(&tile)
        {
            continue;
        }
        let (mut nx, mut ny) = (x - fc * step, y - fr * step);
        if !b.battlefield().ground_passable(tile_at(nx, ny)) {
            let tile = tile_at(x, y); // nearest tile, for the wall clamp
            if fc != 0. {
                nx = f64::from(tile.1) - fc * (0.5 - 0.2); // 0.2 tiles inside the belt's edge.
            } else {
                ny = f64::from(tile.0) - fr * (0.5 - 1e-3); // carry's vertical edge
            }
            if (nx - x) * -fc + (ny - y) * -fr <= 0. {
                continue;
            }
        }
        b.reposition_enemy(id, (nx, ny));
    }
}

fn stack(
    b: &mut Battle,
    actor: usize,
    key: &str,
    mods: Value,
    limit: usize,
    source: Option<usize>,
) {
    let a = b.actor_mut(actor);
    let mut buff = a
        .buffs()
        .iter()
        .find(|f| f.key == key)
        .cloned()
        .unwrap_or_else(|| {
            let mut f = Buff::new(key, mods);
            f.stacks = 0;
            f.source = source;
            f
        });
    buff.stacks = (buff.stacks + 1).min(limit);
    a.put(buff);
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, unit, _| {
        if cfg(b, unit).is_some() {
            b.actor_mut(unit)
                .content_mut()
                .get_or_default::<State>()
                .marks
                .clear();
        }
    });
    h.on_death.on(0, false, |b, unit| {
        if cfg(b, unit).is_some() {
            b.actor_mut(unit)
                .content_mut()
                .get_or_default::<State>()
                .marks
                .clear();
        }
    });
    h.on_attack_buffs.on(0, false, |b, unit, target, hit| {
        let Some(k) = cfg(b, unit) else { return };
        if k.mode == Mode::Push
            && hit.is_skill()
            && b.actors()[target].is_enemy()
            && b.actors()[target].alive
        {
            b.push_enemy(unit, target, k.force, PushDirection::Away, false);
        }
    });
    h.on_skill_open.on(0, false, |b, unit, _| {
        let dt = b.dt();
        let Some(k) = cfg(b, unit) else { return };
        let mut area = Area::default();
        match k.mode {
            Mode::Glue => area.tiles = glue_tiles(b, unit, k.tiles as usize),
            Mode::Belt => {
                let a = &b.actors()[unit];
                let home = a.tile();
                let (fr, fc) = front(a);
                area.fwd = (fr, fc);
                area.tiles.push(home);
                for step in 1..=k.tiles {
                    let tile = (home.0 + step * fr, home.1 + step * fc);
                    if b.battlefield().inside(tile) {
                        area.tiles.push(tile);
                    }
                    if b.battlefield().ground_passable(tile) {
                        area.carry.push(tile);
                    }
                }
            }
            Mode::Push => return,
        }
        let state = b.actor_mut(unit).content_mut().get_or_default::<State>();
        state.area = Some(Rc::new(area));
        // The belt first acts after 0.5 s.
        state.started = false;
        state.gripping = false;
        state.gripped.clear();
        state.next.clear();
        state.contact_age = if k.mode == Mode::Belt { 0. } else { -dt };
    });
    h.on_skill_tick.on_kit::<Kit>(|b, unit, _| {
        if let Some(k) = cfg(b, unit).filter(|k| k.mode != Mode::Push) {
            run_area(b, unit, k);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, unit| {
        if cfg(b, unit).is_some() {
            b.actor_mut(unit)
                .content_mut()
                .get_or_default::<State>()
                .area = None;
        }
    });
    h.on_element_hit.on(20, false, |b, target, hit| {
        if let Some(k) = cfg(b, target) {
            hit.multiplier *= k.taken;
        }
    });
    h.on_element_hit.on(0, false, |b, target, hit| {
        if let Some(unit) = hit.source.filter(|&i| b.actors()[i].blocked_count() > 0)
            && let Some(k) = cfg(b, unit)
            && b.actors()[target].is_enemy()
        {
            hit.multiplier *= k.dealt;
        }
    });
    h.on_damaged
        .from_kit::<Kit>(10, false, |b, source, target, kind, amount, _, _| {
            if let Some(unit) = source.filter(|&i| cfg(b, i).is_some())
                && amount > 0.
                && kind != DamageType::Element
                // Apply the talent only when the affected target is an enemy.
                && b.actors()[target].is_field_enemy()
            {
                b.actor_mut(unit)
                    .content_mut()
                    .get_or_default::<State>()
                    .marks
                    .insert(target);
            }
        });
    h.on_damaged
        .from_kit::<Kit>(-10, false, |b, source, target, kind, amount, _, _| {
            let Some(unit) = source else { return };
            let Some(k) = cfg(b, unit) else { return };
            let e = &b.actors()[target];
            if kind != DamageType::Phys || amount <= 0. || !e.is_enemy() || e.hp() <= 0. {
                return;
            }
            if let Some(mut lock) = e.buffs().iter().find(|f| f.key == "erosionBurst").cloned() {
                if k.dec > 0. {
                    lock.left = (lock.left - k.dec).max(0.);
                    b.actor_mut(target).put(lock);
                }
            } else {
                b.add_element(unit, target, "erosion", k.ratio, vec!["talent", "thumpy:theory"]);
            }
        });
    h.on_element_burst.on(0, false, |b, _, _, target, element| {
        if element != "erosion" || !b.actors()[target].is_enemy() {
            return;
        }
        for unit in 0..b.actors().len() {
            let a = &b.actors()[unit];
            if !a.alive || a.hidden {
                continue;
            }
            let Some(k) = cfg(b, unit) else { continue };
            let Some(s) = a.content().get::<State>() else {
                continue;
            };
            let marked = s.marks.contains(&target);
            let e = &b.actors()[target];
            let on_belt = k.mode == Mode::Belt
                && k.break_def != 0.
                && s.area.as_ref().is_some_and(|area| {
                    e.blocker() == Some(unit)
                        || !e.is_flying() && e.overlaps_tiles(&area.tiles, TileCoverage::Collider)
                });
            if marked {
                if k.def != 0. || k.atk != 0. {
                    let mut data = serde_json::Map::new();
                    if k.def != 0. {
                        data.insert("defFlat".into(), json!(k.def));
                    }
                    if k.atk != 0. {
                        data.insert("atkFlat".into(), json!(k.atk));
                    }
                    stack(b, unit, SOLE, Value::Object(data), k.stacks, None);
                }
                if k.shield > 0. {
                    let a = b.actor_mut(unit);
                    // Without the barrier it is created, which adds one share, and then triggered like a held
                    // one, which adds another.
                    let held = a.buffs().iter().find(|f| f.key == BARRIER && f.absorption() > 0.).cloned();
                    let shares = if held.is_some() { 1. } else { 2. };
                    let mut shield = held.unwrap_or_else(|| Buff::new(BARRIER, Value::Null));
                    shield.set_absorption(
                        (shield.absorption() + shares * k.shield).min(k.shield_cap * a.max_hp()),
                    );
                    a.put(shield);
                }
            }
            if on_belt {
                stack(
                    b,
                    target,
                    BELT_BREAK,
                    json!({"defFlat": k.break_def}),
                    1_000_000,
                    Some(unit),
                );
            }
        }
    });
}

fn run_area(b: &mut Battle, unit: usize, k: Kit) {
    let dt = b.dt();
    // Leave the active area visible to nested damage and elemental-burst callbacks during pulses.
    let state = b.actor_mut(unit).content_mut().get_or_default::<State>();
    let Some(area) = state.area.clone() else {
        return;
    };
    if !state.started {
        state.contact_age += dt;
    let start = if k.mode == Mode::Belt { 0.5 } else { FOAM_CONTACT };
    state.started = state.contact_age + 1e-9 >= start;
    state.gripping = k.mode == Mode::Glue && state.contact_age + 1e-9 >= FOAM_SWITCH;
        if !state.started && !state.gripping {
            return;
        }
    }
    if k.mode == Mode::Belt {
        carry(b, k, &area);
    }
    pulse(b, unit, k, &area);
}
