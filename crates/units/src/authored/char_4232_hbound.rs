use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, Calculation, DT, DamageCancellation, DamageEvent,
};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_hbound_1", "skchr_hbound_2"];

#[derive(Clone, Copy, Debug)]
struct Hbound {
    duration: f64,
    interval: f64,
    radius: f64,
    damage: f64,
    heavy_damage: f64,
    heavy_at: f64,
    heavy_skill: bool,
    slow: f64,
    miss: f64,
    heavy_miss: f64,
    heavy_miss_at: f64,
    sp: f64,
}

#[derive(Clone, Copy, Debug)]
struct Zone {
    owner: usize,
    serial: u32,
    x: f64,
    y: f64,
    until: f64,
    config: Hbound,
}

#[derive(Debug, Default)]
struct Zones(Vec<Zone>);

#[derive(Debug, Default)]
struct ZoneCount {
    serial: u32,
    active: u32,
}

#[derive(Debug)]
struct MissRoll {
    volley: Option<u32>,
    miss: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    definition: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &definition["skill"]["bb"];
    let talent = &definition["namedTalents"][0]["bb"];
    let heavy_skill = skill.id == SKILLS[1];
    skill.kind = instant_kind(skill.charges);
    let interval = n(bb, "interval", 1.);
    unit.install_owned_hooks = Some(install_hbound);
    unit.kit_config = Some(Rc::new(Hbound {
        duration: n(bb, "projectile_delay_time", 0.),
        interval: if interval == 0. { 1. } else { interval },
        radius: n(bb, "projectile_range", 1.5),
        damage: n(bb, "atk_scale", 0.),
        heavy_damage: if heavy_skill {
            n(bb, "heavy_atk_scale", 0.)
        } else {
            0.
        },
        heavy_at: n(bb, "value", 3.),
        heavy_skill,
        slow: n(bb, "move_speed", 0.).abs().min(1.),
        miss: n(talent, "hitrate", 0.).abs(),
        heavy_miss: n(talent, "heavy_hitrate", 0.).abs(),
        heavy_miss_at: n(talent, "value", 3.),
        sp: n(&definition["moduleTalents"], "sp_recovery_per_sec", 0.),
    }));
    Ok(())
}

fn enemies(battle: &Battle, zone: Zone) -> Vec<usize> {
    battle
        .centre_foes_in_radius((zone.x, zone.y), zone.config.radius)
        .into_iter()
        .filter(|&i| !battle.actors()[i].is_flying())
        .collect()
}

fn throw_zone(battle: &mut Battle, i: usize, config: Hbound) {
    let owner = &battle.actors()[i];
    let attack = owner.attack();
    let (x, y) = battle
        .current_range_targets(i, false, true, None, 1)
        .first()
        .map_or_else(
            || match owner.dir.as_str() {
                "UP" => (owner.x, owner.y + 1.),
                "DOWN" => (owner.x, owner.y - 1.),
                "LEFT" => (owner.x - 1., owner.y),
                _ => (owner.x + 1., owner.y),
            },
            |&target| battle.actors()[target].position(),
        );
    let count = battle
        .actor_mut(i)
        .content_mut()
        .get_or_default::<ZoneCount>();
    count.serial += 1;
    count.active += 1;
    let serial = count.serial;
    let zone = Zone {
        owner: i,
        serial,
        x,
        y,
        until: battle.time() + config.duration,
        config,
    };
    battle.content_mut().get_or_default::<Zones>().0.push(zone);

    let until = zone.until;
    let mut timers: Vec<(usize, f64)> = Vec::new();
    battle.every_effect(DT, true, move |battle| {
        let now = battle.time();
        if now > until + 1e-9 {
            return false;
        }
        let mut inside = enemies(battle, zone);
        inside.sort_unstable();
        timers.retain(|(j, _)| inside.contains(j));
        for &j in &inside {
            if !timers.iter().any(|(t, _)| *t == j) {
                let first = battle.rng_draw();
                timers.push((j, now + first));
            }
        }
        for (target, next) in timers.iter_mut() {
            if now + 1e-9 < *next || !battle.actors()[*target].alive {
                continue;
            }
            *next += config.interval;
            let target = *target;
            let heavy = config.heavy_skill && battle.actors()[target].mass() >= config.heavy_at;
            let amount = attack * config.damage
                + if heavy {
                    attack * config.heavy_damage
                } else {
                    0.
                };
            let mut hit = DamageEvent::new(None, DamageType::Arts, amount);
            hit.credit = Some(i);
            hit.attack_type = AttackType::Buff;
            hit.calculation = Calculation::Precomputed;
            hit.is_skill = true;
            hit.tags = vec!["dot", "zone"];
            battle.deal_damage(target, hit);
        }
        true
    });
    const SLOW_CHECK: f64 = 0.1;
    if config.slow > 0. {
        let key = format!("hbound:slow:{}:{serial}", i + 1);
        battle.every_effect(SLOW_CHECK, true, move |battle| {
            if battle.time() > zone.until + 1e-9 {
                return false;
            }
            for target in enemies(battle, zone) {
                if config.heavy_skill && battle.actors()[target].mass() < config.heavy_at {
                    continue;
                }
                let mut buff = Buff::new(&key, json!({"moveMul": 1. - config.slow}));
                buff.left = SLOW_CHECK + 0.05;
                buff.source = Some(i);
                battle.actor_mut(target).put(buff);
            }
            true
        });
    }
    battle.after_effect(config.duration, false, move |battle| {
        battle
            .content_mut()
            .get_or_default::<Zones>()
            .0
            .retain(|z| (z.owner, z.serial) != (i, serial));
        battle
            .actor_mut(i)
            .content_mut()
            .get_or_default::<ZoneCount>()
            .active -= 1;
    });
}

fn zone_miss(battle: &mut Battle, _: usize, hit: &mut DamageEvent) {
    let Some(source) = hit
        .source
        .filter(|_| hit.is_attack && matches!(hit.kind, DamageType::Phys | DamageType::Arts))
    else {
        return;
    };
    let enemy = &battle.actors()[source];
    if !enemy.is_enemy() || enemy.is_flying() {
        return;
    }
    let Some(zones) = battle.content().get::<Zones>() else {
        return;
    };
    let cut = zones
        .0
        .iter()
        .filter_map(|zone| {
            let (dx, dy) = (enemy.x - zone.x, enemy.y - zone.y);
            let config = zone.config;
            (battle.time() <= zone.until + 1e-9
                && dx * dx + dy * dy <= config.radius * config.radius + 1e-9)
                .then(|| {
                    if enemy.mass() >= config.heavy_miss_at {
                        config.heavy_miss
                    } else {
                        config.miss
                    }
                })
        })
        .fold(0., f64::max);
    if cut <= 0. {
        return;
    }

    // zonesOf shares the most recent roll across all targets of the same enemy attack.
    let prior = enemy
        .content()
        .get::<MissRoll>()
        .filter(|roll| roll.volley == hit.source_attack);
    let miss = if let Some(roll) = prior {
        roll.miss
    } else {
        let miss = battle.rng_draw() < cut;
        battle.actor_mut(source).content_mut().insert(MissRoll {
            volley: hit.source_attack,
            miss,
        });
        miss
    };
    if miss {
        hit.cancel_for(DamageCancellation::Miss);
    }
}

fn install_hbound(battle: &mut Battle, unit: usize) {
    let config = *battle.actors()[unit].unit_config::<Hbound>().unwrap();
    // zonesOf installs one field listener, which remains after the caster leaves.
    if battle.content().get::<Zones>().is_none() {
        battle.content_mut().insert(Zones::default());
        battle.hooks_mut().on_damage_hit.on(300, false, zone_miss);
    }
    super::tier1::sp_time_bonus(battle, unit, config.sp, |b, i| {
        b.actors()[i]
            .content()
            .get::<ZoneCount>()
            .is_some_and(|count| count.active > 0)
    });
    let h = battle.hooks_mut();
    h.on_skill_open.on_owned(unit, 0, false, |battle, i, _| {
        if battle.hook_owner() == Some(i) {
            let config = *battle.actors()[i].unit_config::<Hbound>().unwrap();
            throw_zone(battle, i, config);
        }
    });
}
