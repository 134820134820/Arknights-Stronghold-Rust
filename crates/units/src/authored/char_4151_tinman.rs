use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, Calculation, DamageEvent, EnemyShotTarget,
};
use simcore_model::math::hypot;
use std::collections::BTreeMap;

pub(super) const SKILLS: &[&str] = &["skchr_tinman_1", "skchr_tinman_2"];
const WITHER: &str = "tinman:wither";

#[derive(Clone, Copy, Debug)]
struct Tinman {
    duration: f64,
    radius: f64,
    damage: f64,
    regen: f64,
    weak: f64,
    wither: f64,
    sp: f64,
}

#[derive(Debug)]
struct Zone {
    source: usize,
    id: usize,
    x: f64,
    y: f64,
    config: Tinman,
    attack: f64,
    held: BTreeMap<usize, u64>,
}

#[derive(Debug, Default)]
struct Zones(Vec<Option<Zone>>);

#[derive(Debug, Default)]
struct Count {
    serial: usize,
    running: usize,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let alternate = k.id == SKILLS[0];
    k.kind = instant_kind(k.charges);
    unit.kit_config = Some(std::sync::Arc::new(Tinman {
        duration: n(
            bb,
            "projectile_delay_time",
            if alternate { 8. } else { 10. },
        ),
        radius: n(bb, "projectile_range", if alternate { 1. } else { 1.5 }),
        damage: n(bb, "atk_scale", 0.),
        regen: if alternate {
            0.
        } else {
            n(bb, "hp_recovery_per_sec_ratio", 0.)
        },
        weak: if alternate {
            (-n(bb, "atk", 0.)).clamp(0., 1.)
        } else {
            0.
        },
        wither: n(&d["namedTalents"][1]["bb"], "skill@damage_scale", 1.),
        sp: n(&d["moduleTalents"], "sp_recovery_per_sec", 0.),
    }));
    unit.install_owned_hooks = Some(install_tinman);
    Ok(())
}

fn take_zone(b: &mut Battle, index: usize) -> Option<Zone> {
    b.content_mut().get_or_default::<Zones>().0[index].take()
}

fn sync(b: &mut Battle, index: usize) {
    let Some(mut zone) = take_zone(b, index) else {
        return;
    };
    let Some(kind) = (zone.config.wither > 1. || zone.config.regen > 0.).then_some(zone.config)
    else {
        b.content_mut().get_or_default::<Zones>().0[index] = Some(zone);
        return;
    };
    let point = (zone.x, zone.y);
    let mut targets = Vec::new();
    if kind.wither > 1. {
        targets = b.foes_overlapping_circle(point, kind.radius);
        targets.retain(|&j| !b.actors()[j].is_flying());
    }
    if kind.regen > 0. {
        targets.extend(b.allies_in_radius(zone.source, point, kind.radius));
    }
    let mut old = std::mem::take(&mut zone.held);
    for j in targets {
        let a = &b.actors()[j];
        if let Some(seq) = old
            .remove(&j)
            .filter(|seq| a.buffs().iter().any(|f| f.seq == *seq))
        {
            zone.held.insert(j, seq);
            continue;
        }
        let mut f = if a.is_enemy() {
            // Each zone adds an independent instance; the strongest one applies when damage is taken.
            let mut buff = Buff::new(WITHER, json!({"buffDamageMul": kind.wither}));
            buff.independent_limit = Some(usize::MAX);
            buff
        } else {
            Buff::new(
                &format!("tinman:zone:{}:{}", zone.source + 1, zone.id),
                json!({"hpRegen":zone.attack * kind.regen}),
            )
        };
        f.source = Some(zone.source);
        zone.held.insert(j, a.assign_buff_seq(&mut f));
        b.actor_mut(j).put(f);
    }
    for (j, seq) in old {
        b.actor_mut(j).remove_by_seq(seq);
    }
    b.content_mut().get_or_default::<Zones>().0[index] = Some(zone);
}

/// S2's enemies on the ground inside any of the zones she still has out are weakened.
fn weaken(b: &mut Battle, i: usize, c: Tinman) {
    let zones: Vec<_> = b
        .content_mut()
        .get_or_default::<Zones>()
        .0
        .iter()
        .flatten()
        .filter(|z| z.source == i)
        .map(|z| (z.x, z.y))
        .collect();
    let foes: Vec<_> =
        zones.into_iter().flat_map(|at| b.foes_overlapping_circle(at, c.radius)).collect();
    let all = 0..b.actors().len();
    b.lease_status(all, Status::Weaken, i, c.weak, |b, j| {
        !b.actors()[j].is_flying() && foes.contains(&j)
    });
}

// An enemy entering the zone gets its own damage timer: the first tick comes after a random
// 0 to 1 s, then one every 1 s. Leaving ends it, and entering again draws anew. Draws come from the
// battle's random stream at the entry tick, in actor order.
fn zone_damage(b: &mut Battle, i: usize, x: f64, y: f64, c: Tinman, attack: f64) {
    let dt = b.dt();
    let until = b.time() + c.duration;
    let mut timers: Vec<(usize, f64)> = Vec::new();
    b.every_effect(dt, true, move |b| {
        let now = b.time();
        if now > until + 1e-9 {
            return false;
        }
        let mut inside: Vec<_> = b
            .foes_overlapping_circle((x, y), c.radius)
            .into_iter()
            .filter(|&j| !b.actors()[j].is_flying())
            .collect();
        inside.sort_unstable();
        timers.retain(|(j, _)| inside.contains(j));
        // the zone ends at `until` (its cleanup), and with it any enemy's dot; an enemy only now inside gets none
        let open = now + 1e-9 < until;
        for &j in inside.iter().filter(|_| open) {
            if !timers.iter().any(|(t, _)| *t == j) {
                let first = b.rng_draw();
                timers.push((j, now + first));
            }
        }
        for (target, next) in timers.iter_mut() {
            if now + 1e-9 < *next || !b.actors()[*target].alive {
                continue;
            }
            *next += 1.;
            let mut hit = DamageEvent::sourceless(DamageType::Arts, attack * c.damage, Some(i), Some(i));
            hit.attack_type = AttackType::Buff;
            hit.calculation = Calculation::Precomputed;
            hit.is_skill = true;
            hit.tags = vec!["dot", "zone"];
            b.deal_damage(*target, hit);
        }
        true
    });
}

fn install_tinman(b: &mut Battle, i: usize) {
    let sp = b.actors()[i].unit_config::<Tinman>().unwrap().sp;
    super::tier1::sp_time_bonus(b, i, sp, |b, i| {
        b.actors()[i]
            .content()
            .get::<Count>()
            .is_some_and(|s| s.running > 0)
    });
    // The aim is chosen as the skill opens: a ground enemy in range, else a tile (S2 only; S1 cannot
    // open without an enemy).
    b.hooks_mut()
        .on_skill_open
        .on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let aim = match b.current_range_targets(i, true, true, None, 1).first() {
                Some(&j) => Aim::Enemy(j),
                None => Aim::Tile(front_first_tile(b, i)),
            };
            b.actor_mut(i).content_mut().insert(Input(Some(aim)));
        });
    // The bottle leaves when the cast fires. The enemy-aimed skill picks its ground target at that moment, or with
    // none throws where the opening target is; the tile-aimed skill throws at its tile.
    b.hooks_mut()
        .on_skill_spell
        .on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let aim = b
                .actor_mut(i)
                .content_mut()
                .get_or_default::<Input>()
                .0
                .take();
            let a = &b.actors()[i];
            let c = *a.unit_config::<Tinman>().unwrap();
            let attack = a.attack();
            let from = a.position();
            let (x, y) = match aim {
                Some(Aim::Tile(point)) => point,
                Some(Aim::Enemy(input)) => {
                    let target = b
                        .current_range_targets(i, true, true, None, 1)
                        .first()
                        .copied();
                    b.actors()[target.unwrap_or(input)].position()
                }
                None => front_first_tile(b, i),
            };
            // The bottle counts as running from the throw. It flies to where the target stood, at BOTTLE_SPEED
            // over the
            // ground distance, does nothing on the way, and its zone lasts projectile_delay_time from the landing.
            let count = b.actor_mut(i).content_mut().get_or_default::<Count>();
            count.serial += 1;
            count.running += 1;
            let id = count.serial;
            b.projectile_from(
                i,
                from,
                EnemyShotTarget::Point(x, y),
                BOTTLE_SPEED,
                true,
                move |b, _, _, _| land(b, i, id, (x, y), c, attack),
            );
        });
}

#[derive(Clone, Copy, Debug)]
enum Aim {
    Enemy(usize),
    Tile((f64, f64)),
}

/// The ability the cast opened with and its input.
#[derive(Debug, Default)]
struct Input(Option<Aim>);

/// Target tile of S2: of the tiles in range, the least turned from Tin Man's facing, then the farthest,
/// then range order. Returns the tile's centre.
fn front_first_tile(b: &Battle, i: usize) -> (f64, f64) {
    let a = &b.actors()[i];
    let (x, y) = a.position();
    let facing = match a.dir.as_str() {
        "UP" => (0., 1.),
        "DOWN" => (0., -1.),
        "LEFT" => (-1., 0.),
        _ => (1., 0.),
    };
    let angle = |(dx, dy): (f64, f64)| {
        let length = hypot(dx, dy);
        if length < 1e-9 {
            0.
        } else {
            ((dx * facing.0 + dy * facing.1) / length)
                .clamp(-1., 1.)
                .acos()
        }
    };
    let mut best: Option<((f64, f64), f64, f64)> = None;
    for (row, col) in b.range_tiles_of(i) {
        let tile = (f64::from(col), f64::from(row));
        let offset = (tile.0 - x, tile.1 - y);
        let (turn, far) = (angle(offset), hypot(offset.0, offset.1));
        let better =
            best.is_none_or(|(_, t, f)| turn < t - 1e-6 || (turn <= t + 1e-6 && far > f + 1e-6));
        if better {
            best = Some((tile, turn, far));
        }
    }
    best.map_or((x + facing.0, y + facing.1), |(tile, _, _)| tile)
}

/// Tiles per second.
const BOTTLE_SPEED: f64 = 3.;

fn land(b: &mut Battle, i: usize, id: usize, (x, y): (f64, f64), c: Tinman, attack: f64) {
    let zones = &mut b.content_mut().get_or_default::<Zones>().0;
    let index = zones.len();
    zones.push(Some(Zone {
        source: i,
        id,
        x,
        y,
        config: c,
        attack,
        held: BTreeMap::new(),
    }));
    // Coverage is tracked from landing on, and the zone can outlive its caster.
    let coverage = (c.wither > 1. || c.regen > 0.).then(|| {
        let hooks = b.hooks_mut();
        let tick = hooks.on_tick.on(0, false, move |b, _| sync(b, index));
        let hit = hooks
            .on_damage_hit
            .on(0, false, move |b, _, _| sync(b, index));
        (tick, hit)
    });
    let weakens = (c.weak > 0.)
        .then(|| b.hooks_mut().on_tick.on(0, false, move |b, _| weaken(b, i, c)));
    b.after_effect(c.duration, false, move |b| {
        if let Some(tick) = weakens {
            tick.remove();
        }
        if let Some((tick, hit)) = coverage {
            tick.remove();
            hit.remove();
        }
        if let Some(zone) = take_zone(b, index) {
            for (j, seq) in zone.held {
                b.actor_mut(j).remove_by_seq(seq);
            }
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Count>()
                .running -= 1;
        }
        if c.weak > 0. {
            weaken(b, i, c);
        }
    });
    sync(b, index);
    if c.damage > 0. {
        zone_damage(b, i, x, y, c, attack);
    }
    if c.weak > 0. {
        weaken(b, i, c);
    }
}
