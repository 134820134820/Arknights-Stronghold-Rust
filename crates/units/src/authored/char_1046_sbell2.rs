use super::*;
use simcore_engine::engine::{Attr, Battle, DT, DamageEvent, Flag, PushDirection, StatusEvent};
use simcore_model::{grid::Tile, math::hypot};
use std::collections::BTreeMap;

const ICE: &str = "token_10058_sbell2_icetgt";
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
    last: BTreeMap<usize, Tile>,
    acc: f64,
    dot_acc: f64,
    spread: Option<i32>,
    blessed: bool,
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
    let field = snow(b, i);
    let cur = field.tiles.get(&p).copied().unwrap_or(0);
    let spread = field.spread;
    if cur >= c.max {
        let Some(left) = spread else { return false };
        if freeze_tile(b, i, p) {
            return true;
        }
        if left <= 0 {
            return false;
        }
        let next = [(0, 1), (1, 0), (0, -1), (-1, 0)]
            .map(|(r, col)| (p.0 + r, p.1 + col))
            .into_iter()
            .filter(|&q| b.battlefield().ground_terrain(q))
            .map(|q| {
                (
                    q,
                    b.actors()[i]
                        .content()
                        .get::<Snow>()
                        .and_then(|s| s.tiles.get(&q))
                        .copied()
                        .unwrap_or(0),
                )
            })
            .filter(|&(_, layers)| layers < c.max)
            .min_by_key(|&(_, layers)| layers);
        let Some((q, _)) = next else { return false };
        snow(b, i).spread = Some(left - 1);
        return add_snow(b, i, q, c);
    }
    field.tiles.insert(p, cur + 1);
    if spread.is_some() && cur + 1 >= c.max {
        freeze_tile(b, i, p);
    }
    true
}

// sbell2 talents[0].lay
fn lay(b: &mut Battle, i: usize, c: Config) {
    for p in b.range_tiles_of(i).collect::<Vec<_>>() {
        add_snow(b, i, p, c);
    }
}

fn damage(b: &mut Battle, i: usize, j: usize, scale: f64, skill: bool, tags: &[&'static str]) {
    let mut d = DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].s.atk * scale);
    d.is_skill = skill;
    d.tags.extend_from_slice(tags);
    b.deal_damage(j, d);
}

/// Snow slows an enemy by its layers while she is up and it stands on it.
fn hold_snow(b: &mut Battle, i: usize, c: Config) {
    if c.slow == 0. {
        return;
    }
    let up = b.actors()[i].alive && !b.actors()[i].hidden;
    let tiles = if up { snow(b, i).tiles.clone() } else { BTreeMap::new() };
    let all = 0..b.actors().len();
    b.lease_strongest_by(
        all,
        "sbell2:snow",
        i,
        |b, j| {
            let e = &b.actors()[j];
            if !e.is_enemy() || !e.alive || e.hidden {
                return None;
            }
            tiles.get(&e.tile()).map(|&layers| f64::from(layers))
        },
        |_, _, layers| serde_json::json!({"moveMul": (1. + c.slow * layers).max(0.)}),
    );
}

// sbell2 talents[0] tick
fn snow_tick(b: &mut Battle, i: usize, c: Config) {
    let interval = if b.actors()[i].active {
        c.active_interval
    } else {
        c.interval
    };
    let field = snow(b, i);
    field.acc += DT;
    if field.acc + 1e-9 >= interval {
        field.acc = 0.;
        lay(b, i, c);
    }
    if snow(b, i).tiles.is_empty() {
        return;
    }
    let active = snow(b, i).spread.is_some();
    for j in 0.. {
        let Some(e) = b.actors().get(j) else { break };
        if !e.is_enemy() || !e.alive || e.hidden {
            continue;
        }
        let p = e.tile();
        let field = snow(b, i);
        if field.last.get(&j) != Some(&p) {
            let prev = field.last.insert(j, p);
            let had = prev.is_some_and(|q| {
                !b.actors()[j].is_flying() && snow(b, i).tiles.remove(&q).is_some()
            });
            if !b.actors()[j].is_flying() && snow(b, i).tiles.contains_key(&p) && c.damage > 0. {
                damage(b, i, j, c.damage, false, &["talent", "snow"]);
            }
            if active
                && had
                && !snow(b, i).tiles.contains_key(&p)
                && b.actors()[j].alive
                && c.skill_cold > 0.
            {
                b.apply_status(Some(i), j, StatusEvent::new(Status::Cold, c.skill_cold));
            }
        }
    }
    let field = snow(b, i);
    if !active || c.dot <= 0. {
        field.dot_acc = 0.;
        return;
    }
    field.dot_acc += DT;
    if field.dot_acc + 1e-9 < 1. {
        return;
    }
    field.dot_acc -= 1.;
    let keys = field
        .tiles
        .keys()
        .map(|(r, c)| (r * 21 + c) as u16)
        .collect::<Vec<_>>();
    for j in 0.. {
        let Some(e) = b.actors().get(j) else { break };
        let hit = if e.enemy_shape().is_some() {
            b.body_in_keys(j, &keys)
        } else {
            let (r, col) = e.tile();
            keys.contains(&((r * 21 + col) as u16))
        };
        if e.is_enemy() && e.alive && !e.hidden && !e.is_flying() && hit {
            damage(b, i, j, c.dot, true, &["skill", "snow"]);
        }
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
        damage(b, i, j, c.scale, true, &["skill"]);
        if b.actors()[j].alive {
            if c.skill_cold > 0. {
                b.apply_status(Some(i), j, StatusEvent::new(Status::Cold, c.skill_cold));
            }
            if !b.actors()[j].is_flying() {
                b.push_enemy(i, j, c.force, PushDirection::FixedFacing, false);
            }
        }
    }
}

fn snow_forward(b: &mut Battle, i: usize, c: Config) {
    let (fr, fc) = match b.actors()[i].dir.as_str() {
        "UP" => (1, 0),
        "DOWN" => (-1, 0),
        "LEFT" => (0, -1),
        _ => (0, 1),
    };
    let (r, col) = b.actors()[i].tile();
    for d in 1..=c.forward {
        let p = (r + d * fr, col + d * fc);
        if !b.battlefield().inside(p) {
            break;
        }
        add_snow(b, i, p, c);
    }
}

// S3 start: lure every enemy in range except fliers and bosses.
fn lure(b: &mut Battle, i: usize, c: Config) {
    for j in b.range_targets_in_index_order(i, false) {
        if b.actors()[j].is_flying() || b.actors()[j].is_boss() {
            continue;
        }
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
        s.tiles.clear();
        s.acc = 0.;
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
    h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            snow(b, i).blessed = false;
        }
    });
    h.on_damage_taken.on_owned(unit, 0, false, |b, i, d, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = *b.actors()[i].unit_config::<Config>().unwrap();
        if d.kind != DamageType::Element && c.cold > 0. {
            // An untargetable, invulnerable or invisible attacker is not chilled.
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
        .on_owned(unit, -50, false, |b, i, _, _, prevented| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let c = *b.actors()[i].unit_config::<Config>().unwrap();
            if *prevented || snow(b, i).blessed {
                return;
            }
            *prevented = true;
            snow(b, i).blessed = true;
            let hp = (b.actors()[i].max_hp() * c.revive).max(1.);
            b.actor_mut(i).set_current_hp(hp);
            if c.self_freeze > 0. {
                let mut e = StatusEvent::new(Status::Freeze, c.self_freeze);
                e.force = true;
                b.apply_status(Some(i), i, e);
            }
            if c.freeze > 0. {
                for j in b.range_targets_in_index_order(i, false) {
                    b.apply_status(Some(i), j, StatusEvent::new(Status::Freeze, c.freeze));
                }
            }
        });
    h.on_skill_open.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            let c = *b.actors()[i].unit_config::<Config>().unwrap();
            match c.kind {
                1 => snow_forward(b, i, c),
                2 => snow(b, i).spread = Some(c.spread), // S2 start
                3 if c.lure > 0. => lure(b, i, c),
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
