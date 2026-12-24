// 麦哲伦 and her drones.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DeathReason, Flag};

pub(super) const SKILLS: &[&str] = &["skchr_mgllan_1", "skchr_mgllan_2", "skchr_mgllan_3"];
const DRONES: &[&str] = &[
    "token_10005_mgllan_drone1",
    "token_10005_mgllan_drone2",
    "token_10005_mgllan_drone3",
];
// Drone blast radius in tiles; larger with S3.
const BLAST: f64 = 0.75;
const BLAST_S3: f64 = 1.25;
const HIDDEN: &str = "mgllan:eHidden";

#[derive(Clone, Copy, Debug)]
struct Magallan {
    mode: usize,
    initial: f64,
    charge: f64,
    capacity: f64,
    limit: usize,
    buff: f64,
    pulse: f64,
    passive: f64,
    active: f64,
}

#[derive(Debug)]
struct Drone {
    mode: usize,
    hidden: f64,
    owner_hidden: f64,
    hidden_range: Range,
}

#[derive(Debug, Default)]
struct PulseAt(f64);
#[derive(Debug, Default)]
struct DeployedAt(f64);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let mode = SKILLS
        .iter()
        .position(|&id| s.id == id)
        .ok_or("unsupported Magallan skill")?;
    let b = &d["skill"]["bb"];
    let talent = d["baseTalents"]
        .get(0)
        .unwrap_or(&d["namedTalents"][0]["bb"]);
    let charge = n(talent, "cnt", 0.).floor().max(0.);
    let stock = &d["summonDeckStats"][DRONES[mode]];
    let limit = n(stock, "deployLimit", 1.);
    let module = &d["loadout"];
    let sum_y = d["moduleActive"] == true
        && (module["diy"]["uniEquipId"] == "uniequip_003_mgllan"
            || module["moduleId"] == "uniequip_003_mgllan");
    let buff = match mode {
        1 => {
            let v = n(b, "attack_speed", 0.);
            push_mod(&mut s.mods, "aspd", v);
            v
        }
        2 => {
            let v = n(b, "atk", 0.);
            push_mod(&mut s.mods, "atkPct", v);
            v
        }
        _ => 0.,
    };
    u.board_token = Some(drone_kit);
    u.install_owned_hooks = Some(install_magallan);
    u.kit_config = Some(std::sync::Arc::new(Magallan {
        mode,
        charge,
        capacity: n(stock, "deckStack", charge).floor().max(0.),
        limit: if limit > 0. {
            limit.ceil() as usize
        } else {
            usize::MAX
        },
        initial: if sum_y {
            n(&d["traitBb"], "cnt", 0.).floor().max(0.)
        } else {
            0.
        },
        buff,
        pulse: n(b, "attack@interval", 3.),
        passive: n(b, "attack@sluggish", 0.),
        active: n(b, "attack@frozen_duration", 0.),
    }));
    Ok(())
}

fn drone_kit(_: &UnitContent, u: &mut UnitContent, d: &Value) -> Result<bool, String> {
    let Some(mode) = DRONES.iter().position(|&id| id == u.id) else {
        return Ok(false);
    };
    let talent = |key| {
        d["talents"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| num(&t["bb"][key]).is_some())
    };
    let owner_hidden = talent("e_hidden_duration");
    let fallback = [[1, 0], [0, -1], [0, 0], [0, 1], [-1, 0]];
    u.kit_config = Some(std::sync::Arc::new(Drone {
        mode,
        hidden: talent("hidden_duration").map_or(20., |t| n(&t["bb"], "hidden_duration", 20.)),
        owner_hidden: owner_hidden.map_or(0., |t| n(&t["bb"], "e_hidden_duration", 0.)),
        hidden_range: owner_hidden
            .and_then(|t| grid(&t["rangeGrid"]))
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| fallback.to_vec()),
    }));
    u.skill = None;
    if mode == 0 {
        u.profile.no_attack = true;
    }
    if mode == 2 {
        u.profile.splash_radius = BLAST;
    }
    u.initial_token_flags
        .after
        .push(("mgllan:drone:abnormal", json!({"noHeal":true})));
    Ok(true)
}

fn standing(b: &Battle, i: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.alive
                && !a.hidden
                && a.summon_owner() == Some(i)
                && a.unit_config::<Drone>().is_some()
        })
        .map(|(j, _)| j)
        .collect()
}

fn sync_drone(b: &mut Battle, i: usize, j: usize, c: Magallan) {
    let (key, attr) = match c.mode {
        1 => ("mgllan:s2:drone", "aspd"),
        2 => ("mgllan:s3:drone", "atkPct"),
        _ => return,
    };
    let active = b.actors()[i].active;
    let drone = b.actor_mut(j);
    if c.mode == 2 && drone.unit_config::<Drone>().is_some_and(|d| d.mode == 2) {
        drone.set_splash_radius(if active { BLAST_S3 } else { BLAST });
    }
    if active {
        drone.put(Buff::new(key, json!({(attr):c.buff})));
    } else {
        drone.remove(key);
    }
}

fn restart_pulse(b: &mut Battle, i: usize, c: Magallan) {
    if c.mode == 0 && c.pulse > 0. {
        let next = b.time() + c.pulse;
        b.actor_mut(i).content_mut().insert(PulseAt(next));
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Magallan>().copied() else {
            return;
        };
        let limit = c.limit;
        b.set_device_stock(i, c.capacity, c.initial);
        b.set_summon_deploy_limit(i, limit);
        if c.mode == 0 {
            b.set_summon_trigger_areas(i, standing, true, None);
        }
    });
    h.on_deploy.on(100, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Magallan>().copied() {
            b.recharge_devices(i, c.charge);
            restart_pulse(b, i, c);
        }
    });
    h.on_deploy.on(0, false, |b, j, _| {
        let a = &b.actors()[j];
        let Some(drone) = a.unit_config::<Drone>() else {
            return;
        };
        let Some(i) = a.summon_owner() else { return };
        let Some(c) = b.actors()[i].unit_config::<Magallan>().copied() else {
            return;
        };
        let hidden = drone.hidden;
        let now = b.time();
        let a = b.actor_mut(j);
        a.content_mut().insert(DeployedAt(now));
        if hidden > 0. {
            let mut f = Buff::new("mgllan:drone:hidden", Value::Null);
            f.flags = json!({"stealth":true});
            f.left = hidden;
            a.put(f);
        }
        sync_drone(b, i, j, c);
    });
    h.on_death.on(50, false, |b, i| {
        if b.actors()[i].unit_config::<Magallan>().is_none() {
            return;
        }
        for j in standing(b, i) {
            b.retreat(j, DeathReason::Retreat, false, false);
        }
    });
    h.on_death.on(-10, false, |b, j| {
        let a = &b.actors()[j];
        if a.unit_config::<Drone>().is_some()
            && let Some(owner) = a.summon_owner()
            && let Some(c) = b.actors()[owner].unit_config::<Magallan>()
        {
            b.wait_for_summon_deck(j, c.limit);
        }
    });
    h.on_skill_start.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Magallan>().copied() {
            restart_pulse(b, i, c);
            for j in standing(b, i) {
                sync_drone(b, i, j, c);
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Magallan>().copied() {
            restart_pulse(b, i, c);
            for j in standing(b, i) {
                let a = &b.actors()[j];
                if b.actors()[i].alive && !a.flag(Flag::Stun) && !a.flag(Flag::Silence) {
                    b.recharge_devices(i, 1.);
                    b.retreat(j, DeathReason::Retreat, false, false);
                } else {
                    sync_drone(b, i, j, c);
                }
            }
        }
    });
    h.on_before_attack.on(0, false, |b, j, targets, _, _| {
        let a = &b.actors()[j];
        let Some(drone) = a.unit_config::<Drone>() else {
            return;
        };
        let Some(i) = a.summon_owner() else { return };
        let owner = &b.actors()[i];
        let Some(c) = owner.unit_config::<Magallan>() else {
            return;
        };
        if owner.active && c.mode == 1 && drone.mode == 1 {
            let all = b.unsorted_range_targets(j);
            if !all.is_empty() {
                *targets = all;
            }
        }
    });
}

// Per-tick updates of 光学折射配件 and S1.
fn install_magallan(b: &mut Battle, owner: usize) {
    b.hooks_mut().on_tick.on_owned(owner, 0, false, |b, now| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Magallan>().copied() else {
            return;
        };
        let up = a.alive && !a.hidden;
        let want = up
            && standing(b, i).into_iter().any(|j| {
                let drone = &b.actors()[j];
                drone.unit_config::<Drone>().is_some_and(|d| {
                    d.owner_hidden > 0.
                        && drone
                            .content()
                            .get::<DeployedAt>()
                            .is_some_and(|t| now < t.0 + d.owner_hidden - 1e-9)
                        && b.inside_range(j, i, &d.hidden_range)
                })
            });
        let has = a.buffs().iter().any(|f| f.key == HIDDEN);
        if want && !has {
            let mut f = Buff::new(HIDDEN, Value::Null);
            f.flags = json!({"stealth":true});
            b.actor_mut(i).put(f);
        } else if !want && has {
            b.actor_mut(i).remove(HIDDEN);
        }
        let a = &b.actors()[i];
        if c.mode != 0
            || !up
            || !a
                .content()
                .get::<PulseAt>()
                .is_some_and(|t| now + 1e-9 >= t.0)
        {
            return;
        }
        let (status, duration) = if a.active {
            (Status::Bind, c.active)
        } else {
            (Status::Sluggish, c.passive)
        };
        b.actor_mut(i).content_mut().get_or_default::<PulseAt>().0 += c.pulse;
        if duration <= 0. {
            return;
        }
        let mut hits = std::collections::BTreeSet::new();
        for j in std::iter::once(i).chain(standing(b, i)) {
            for e in b.range_targets_in_index_order(j, false) {
                if hits.insert(e) {
                    b.status(j, e, status, duration);
                }
            }
        }
    });
}
