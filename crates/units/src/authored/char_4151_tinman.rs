use super::*;
use serde_json::json;
use simcore_engine::engine::{AttackType, Battle, Buff, Calculation, DT, DamageEvent, StatusEvent};
use std::{collections::BTreeMap, rc::Rc};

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
    alternate: bool,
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
    unit.kit_config = Some(Rc::new(Tinman {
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
        alternate,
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
        targets = b.foes_in_radius(point, kind.radius);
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
            // refreshTinmanWither uses independent instances and selects the strongest at injury.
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

fn pulse(b: &mut Battle, i: usize, x: f64, y: f64, c: Tinman, attack: f64, damage: bool) {
    for j in b.foes_in_radius((x, y), c.radius) {
        if b.actors()[j].is_flying() {
            continue;
        }
        if c.weak > 0. {
            let mut event = StatusEvent::new(Status::Weaken, 0.25 + 0.05);
            event.value = Some(c.weak);
            b.apply_status(Some(i), j, event);
        }
        if damage && c.damage > 0. {
            let mut hit = DamageEvent::new(None, DamageType::Arts, attack * c.damage);
            hit.credit = Some(i);
            hit.attack_type = AttackType::Buff;
            hit.calculation = Calculation::Precomputed;
            hit.is_skill = true;
            hit.tags = vec!["dot", "zone"];
            b.deal_damage(j, hit);
        }
    }
}

fn zone_damage(b: &mut Battle, i: usize, x: f64, y: f64, c: Tinman, attack: f64) {
    let until = b.time() + c.duration;
    let mut timers: Vec<(usize, f64)> = Vec::new();
    b.every_effect(DT, true, move |b| {
        let now = b.time();
        if now > until + 1e-9 {
            return false;
        }
        let mut inside: Vec<_> = b
            .foes_in_radius((x, y), c.radius)
            .into_iter()
            .filter(|&j| !b.actors()[j].is_flying())
            .collect();
        inside.sort_unstable();
        timers.retain(|(j, _)| inside.contains(j));
        for &j in &inside {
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
            let mut hit = DamageEvent::new(None, DamageType::Arts, attack * c.damage);
            hit.credit = Some(i);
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
    b.hooks_mut()
        .on_skill_open
        .on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            let c = *a.unit_config::<Tinman>().unwrap();
            let attack = a.attack();
            let (x, y) = b
                .current_range_targets(i, true, true, None, 1)
                .into_iter()
                .next()
                .or_else(|| {
                    b.current_range_targets(i, true, false, None, 1)
                        .into_iter()
                        .next()
                })
                .map_or_else(
                    || {
                        let (x, y) = a.position();
                        match a.dir.as_str() {
                            "UP" => (x, y + 1.),
                            "DOWN" => (x, y - 1.),
                            "LEFT" => (x - 1., y),
                            _ => (x + 1., y),
                        }
                    },
                    |j| b.actors()[j].position(),
                );
            let count = b.actor_mut(i).content_mut().get_or_default::<Count>();
            count.serial += 1;
            count.running += 1;
            let id = count.serial;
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
            // startTinmanCoverage subscribes at landing, and the zone can outlive its caster.
            let coverage = (c.wither > 1. || c.regen > 0.).then(|| {
                let hooks = b.hooks_mut();
                let tick = hooks.on_tick.on(0, false, move |b, _| sync(b, index));
                let hit = hooks
                    .on_damage_hit
                    .on(0, false, move |b, _, _| sync(b, index));
                (tick, hit)
            });
            b.after_effect(c.duration, false, move |b| {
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
            });
            sync(b, index);
            let step = if c.alternate { 0.25 } else { 1. };
            let total = (c.duration / step).round().max(1.) as usize;
            let mut elapsed = 0;
            if !c.alternate && c.damage > 0. {
                zone_damage(b, i, x, y, c, attack);
            }
            b.every_effect(step, true, move |b| {
                sync(b, index);
                pulse(b, i, x, y, c, attack, c.alternate && elapsed % 4 == 0);
                elapsed += 1;
                elapsed < total
            });
        });
}
