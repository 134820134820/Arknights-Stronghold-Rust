// 白铁 and his devices.
use super::*;
use simcore_engine::engine::{Cadence, Schedule};
use simcore_engine::engine::{SpGainOptions, SpSource};
use serde_json::json;
use simcore_engine::engine::{RedeployCost, Battle, Buff, DamageEvent, HealOptions};
use std::collections::BTreeMap;

pub(super) const SKILLS: &[&str] = &["skchr_ironmn_1", "skchr_ironmn_2", "skchr_ironmn_3"];
const DEVICES: [&str; 3] = [
    "token_10027_ironmn_pile1",
    "token_10027_ironmn_pile2",
    "token_10027_ironmn_pile3",
];
const X4: [[i32; 2]; 9] = [
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];
#[derive(Debug)]
struct Engineer {
    mode: usize,
    cap: f64,
    prob: f64,
    gain: f64,
    grid: Vec<[i32; 2]>,
    scale: f64,
    interval: f64,
}
#[derive(Debug, Default)]
struct WithdrawingWithOwner(bool);
#[derive(Debug, Clone, Copy)]
enum DeviceKind {
    Fire {
        atk: f64,
        scale: f64,
    },
    Supply {
        period: f64,
        active_period: f64,
        drain: f64,
        active_drain: f64,
    },
    Crab {
        resist: f64,
        repair: f64,
        scale: f64,
        splash: f64,
        drain: f64,
    },
}
#[derive(Debug, Clone)]
struct Device {
    kind: DeviceKind,
    speed: f64,
    recovery: f64,
    return_time: f64,
    shot_grid: Vec<[i32; 2]>,
}
#[derive(Default, Debug)]
struct Supply {
    active: Option<bool>,
    next: BTreeMap<usize, Schedule>,
    bleed_at: Option<Schedule>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let mode = skill_index(SKILLS, &k.id).ok_or_else(|| format!("unknown kit skill {}", k.id))? + 1;
    match mode {
        1 => {
            k.attack.enabled = true;
            k.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
        }
        2 => {
            push_mod(&mut k.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(&mut k.mods, "defPct", n(bb, "def", 0.));
            k.attack.hit_all_blocked = Some(true);
        }
        _ => {
            attack_bonus(k, bb);
            push_mod(&mut k.mods, "aspd", n(bb, "attack_speed", 0.));
        }
    }
    let t = &d["namedTalents"];
    let tal = &t[1]["bb"];
    u.kit_config = Some(std::sync::Arc::new(Engineer {
        mode,
        cap: n(&t[0]["bb"], "cnt", 3.) + n(&d["traitBb"], "cnt", 0.),
        prob: n(tal, "prob", 0.),
        gain: n(tal, "cnt", 1.),
        grid: grid(&t[1]["rangeGrid"]).unwrap_or_else(|| X4.to_vec()),
        scale: n(bb, "fake_scale", 1.),
        interval: n(bb, "fake_interval", 3.5),
    }));
    u.board_token = Some(device_kit);
    Ok(())
}
pub(super) fn token_value(raw: &Value, key: &str) -> Option<f64> {
    raw["talents"]
        .as_array()?
        .iter()
        .find_map(|t| t["bb"][key].as_f64())
}
fn device_kit(owner: &UnitContent, dev: &mut UnitContent, raw: &Value) -> Result<bool, String> {
    let Some(mode) = DEVICES.iter().position(|&id| id == dev.id) else {
        return Ok(false);
    };
    let c = owner
        .kit_config
        .as_deref()
        .and_then(|v| v.downcast_ref::<Engineer>())
        .unwrap();
    let stat = |key: &str, default: f64| token_value(raw, key).unwrap_or(default);
    let bb = &raw["skill"]["bb"];
    dev.profile.no_attack = true;
    dev.skill = None;
    let kind = match mode {
        0 => DeviceKind::Fire {
            atk: stat("atk", 0.),
            scale: n(bb, "talent_scale", c.scale),
        },
        1 => {
            let drain = stat("hp_ratio", 0.);
            DeviceKind::Supply {
                period: stat("default.interval", 3.5),
                active_period: n(bb, "s2.interval", c.interval),
                drain,
                active_drain: n(bb, "s2.hp_ratio", 2. * drain),
            }
        }
        _ => {
            dev.profile.can_hit_fly = true;
            let mut k = skill_definition(&raw["skill"])?;
            k.kind = SkillKind::Instant;
            dev.skill = Some(k);
            DeviceKind::Crab {
                resist: stat("damage_resistance", 0.),
                repair: n(&raw["traitBb"], "hp_ratio", 0.01),
                scale: n(bb, "atk_scale", 1.),
                splash: n(bb, "atk_scale_2", 0.),
                drain: n(bb, "hp_ratio", 0.),
            }
        }
    };
    let flags = if mode == 2 {
        json!({"untargetable":true,"noHeal":true,"isolated":true,"noDisplace":true})
    } else {
        json!({"noHeal":true,"invulnerable":true})
    };
    dev.initial_token_flags.after.push(("ironmn:device", flags));
    dev.kit_config = Some(std::sync::Arc::new(Device {
        kind,
        speed: stat("attack_speed", 0.),
        recovery: stat("sp_recovery_per_sec", 0.),
        return_time: dev.stats.respawn_time,
        shot_grid: grid(&raw["skill"]["rangeGrid"]).unwrap_or_else(|| dev.range.clone()),
    }));
    Ok(true)
}
fn devices_up(b: &Battle, o: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.alive && a.summon_owner() == Some(o) && a.unit_config::<Device>().is_some()
        })
        .map(|(j, _)| j)
        .collect()
}
pub(super) fn ops_on_tiles(b: &Battle, keys: &[u16]) -> Vec<usize> {
    (0..b.actors().len())
        .filter(|&i| {
            let a = &b.actors()[i];
            let (r, c) = a.tile();
            a.is_operator()
                && a.alive
                && !a.hidden
                && keys.contains(&((r * 21 + c) as u16))
                && !a.is_isolated()
        })
        .collect()
}

// The crab alone ignores selection and uses the tile under it and the tile behind.
fn ops_on(b: &Battle, d: usize, crab: bool) -> Vec<usize> {
    if !crab {
        return ops_on_tiles(b, b.actors()[d].range_keys());
    }
    (0..b.actors().len())
        .filter(|&j| {
            let u = &b.actors()[j];
            u.is_operator() && u.alive && !u.hidden
                && b.inside_range(d, j, &[[0, 0], [0, -1]])
        })
        .collect()
}
// Keeps the buff on the wanted units and off all others.
pub(super) fn device_aura(b: &mut Battle, d: usize, key: &str, wanted: &[usize], mods: Value) {
    for j in 0..b.actors().len() {
        let held = b.actors()[j].buffs().iter().find(|v| v.key == key);
        if wanted.contains(&j) {
            if !held.is_some_and(|v| v.mods() == &mods) {
                let mut v = Buff::new(key, mods.clone());
                v.source = Some(d);
                b.actor_mut(j).put(v);
            }
        } else if held.is_some() {
            b.actor_mut(j).remove(key);
        }
    }
}
// Supply device: serves each target on its own timer and loses HP every second. The timers restart when the
// mode changes.
fn supply(b: &mut Battle, d: usize, targets: &[usize], mode: bool, period: f64, drain: f64) {
    let now = b.time();
    let m = b.actor_mut(d).content_mut().get_or_default::<Supply>();
    if m.active != Some(mode) {
        m.active = Some(mode);
        m.next.clear();
        m.bleed_at = Some(Cadence::delayed(1.).starting(now));
    }
    m.next.retain(|j, _| targets.contains(j));
    let mut ready = vec![];
    for &j in targets {
        let at = m.next.entry(j).or_insert_with(|| Cadence::delayed(period).starting(now));
        if at.due(now) {
            ready.push(j);
        }
    }
    let bleed = m.bleed_at.as_mut().is_some_and(|clock| clock.due(now));
    for j in ready {
        b.gain_skill_points(j, 1., SpSource::Device, SpGainOptions::default());
    }
    if bleed && drain > 0. {
        b.apply_skipped_loss(d, b.actors()[d].max_hp() * drain, Some(d), &["device"]);
    }
}
// The crab's shot when the skill starts.
fn fire_crab(b: &mut Battle, d: usize, c: &Device) {
    let DeviceKind::Crab {
        scale,
        splash,
        drain,
        ..
    } = c.kind
    else {
        return;
    };
    let Some(o) = b.actors()[d].summon_owner() else { return };
    let mut targets = b.grid_targets(d, &c.shot_grid, false);
    b.sort_enemy_targets(d, &mut targets, None);
    if drain > 0. {
        b.apply_skipped_loss(d, b.actors()[d].max_hp() * drain, Some(d), &["device"]);
    }
    if let Some(&j) = targets.first().filter(|_| b.actors()[o].alive) {
        let device = b.deployed_ref(d);
        b.projectile_from(
            d,
            b.actors()[d].position(),
            j,
            10.,
            true,
            move |b, t, x, y| {
                let Some(d) = device.live(b) else { return };
                let atk = b.actors()[o].attack();
                let hit = |b: &mut Battle, v, scale| {
                    let mut dmg = crab_shot(d, atk * scale);
                    dmg.is_skill = true;
                    dmg.tags = vec!["summon", "skill"];
                    b.deal_damage(v, dmg);
                };
                if let Some(t) = t.filter(|&t| b.actors()[t].alive) {
                    hit(b, t, scale);
                }
                let (x, y) = t.map_or((x, y), |t| b.actors()[t].position());
                if splash > 0. {
                    for e in b.foes_overlapping_circle((x, y), 1.1).into_iter().filter(|&e| e != j) {
                        hit(b, e, splash);
                    }
                }
            },
        );
    }
}
// Each device's aura and talent, run every tick.
fn device_tick(b: &mut Battle, d: usize, c: Device) {
    let Some((o, c_owner)) = summon_owner_config::<Engineer>(b, d) else { return };
    let mode = c_owner.mode;
    let active = b.actors()[o].alive && b.actors()[o].active;
    let targets = ops_on(b, d, matches!(c.kind, DeviceKind::Crab { .. }));
    if c.speed != 0. {
        device_aura(
            b,
            d,
            &format!("ironmn:aspd:{}", d + 1),
            &targets,
            json!({"aspd":c.speed}),
        );
    }
    match c.kind {
        DeviceKind::Fire { atk, scale } => {
            if atk != 0. {
                device_aura(
                    b,
                    d,
                    &format!("ironmn:pile1:{}", d + 1),
                    &targets,
                    json!({"atkPct":atk*if active&&mode==1{scale}else{1.}}),
                );
            }
        }
        DeviceKind::Supply {
            period,
            active_period,
            drain,
            active_drain,
        } => {
            let on = active && mode == 2;
            supply(
                b,
                d,
                &targets,
                on,
                if on { active_period } else { period },
                if on { active_drain } else { drain },
            );
        }
        DeviceKind::Crab { resist, .. } => {
            if resist > 0. {
                device_aura(
                    b,
                    d,
                    &format!("ironmn:crab:{}", d + 1),
                    &targets,
                    json!({"physTakenMul":1.-resist}),
                );
            }
        }
    }
}
// Module talent, run every tick.
fn recovery(b: &mut Battle, o: usize) {
    let c = b.actors()[o].unit_config::<Engineer>().unwrap();
    let rate = b.actors().iter().find_map(|a| {
        (a.summon_owner() == Some(o))
            .then(|| a.unit_config::<Device>())
            .flatten()
            .map(|v| v.recovery)
            .filter(|v| *v > 0.)
    });
    if let Some(rate) = rate {
        let want = b.actors()[o].alive
            && devices_up(b, o)
                .into_iter()
                .any(|j| b.inside_range(o, j, &c.grid));
        let key = "talent:ironmn:spRecover";
        let held = b.actors()[o].buffs().iter().any(|v| v.key == key);
        if want && !held {
            b.actor_mut(o)
                .put(Buff::new(key, json!({"spRecoveryFlat":rate})));
        } else if !want && held {
            b.actor_mut(o).remove(key);
        }
    }
}
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Engineer>() {
            b.set_device_stock(i, c.cap, 0.);
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Engineer>() {
            b.recharge_devices(i, c.cap);
        } else if let Some(c) = b.actors()[i].unit_config::<Device>() {
            match c.kind {
                DeviceKind::Crab { .. } => b.set_ally_target(i, true),
                DeviceKind::Supply { .. } => {
                    b.actor_mut(i).content_mut().insert(Supply::default());
                }
                _ => {}
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Engineer>() {
            if c.mode != 2 {
                b.recharge_devices(i, 1.);
            }
        } else if let Some(c) = b.actors()[i].unit_config::<Device>().cloned() {
            fire_crab(b, i, &c);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Engineer>() {
            match c.mode {
                1 => {
                    for j in devices_up(b, i) {
                        b.knock_out(j);
                    }
                }
                2 => b.recharge_devices(i, 1.),
                _ => {}
            }
        }
    });
    h.on_death.on(10, false, |b, d| {
        if let Some(c) = b.actors()[d].unit_config::<Device>().cloned() {
            for prefix in ["ironmn:aspd", "ironmn:pile1", "ironmn:crab"] {
                device_aura(b, d, &format!("{}:{}", prefix, d + 1), &[], Value::Null);
            }
            if matches!(c.kind, DeviceKind::Crab { .. }) {
                b.set_ally_target(d, false);
            }
        }
    });
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Engineer>().is_some() {
            for device in devices_up(b, i) {
                b.actor_mut(device).content_mut().insert(WithdrawingWithOwner(true));
                b.withdraw_token(device);
            }
        }
    });
    h.on_death.on(-10, false, |b, d| {
        let Some(dev) = b.actors()[d].unit_config::<Device>() else {
            return;
        };
        let delay = dev.return_time;
        let with_owner = std::mem::take(
            &mut b.actor_mut(d).content_mut().get_or_default::<WithdrawingWithOwner>().0,
        );
        let Some((o, c)) = summon_owner_config::<Engineer>(b, d) else { return };
        if !with_owner && b.actors()[o].alive && !b.actors()[o].hidden
            && b.inside_range(o, d, &c.grid) && c.prob > 0. {
            let (p, g) = (c.prob, c.gain);
            if b.rng_draw() < p {
                b.recharge_devices(o, g);
            }
        }
        b.return_stocked_device(d, delay, RedeployCost::Base);
    });
    h.on_damage_hit.to_kit::<Device>(100, false, |b, d, hit| {
        if let Some(DeviceKind::Crab { repair, .. }) =
            b.actors()[d].unit_config::<Device>().map(|c| c.kind)
        {
            if !b.actors()[d].alive {
                return;
            }
            hit.cancel = true;
            if !b.actors()[d].active {
                b.gain_skill_points(d, 1., SpSource::Hurt, SpGainOptions::default());
            }
            if repair > 0.
                && hit.source.or(hit.credit).is_some_and(|i| {
                    b.actors()[i].is_operator()
                        && b.actors()[i].unit_content().is_some_and(|u| {
                            u.profession == "SUPPORT"
                                && matches!(
                                    u.profile.trait_behavior,
                                    Some(TraitBehavior::Craftsman)
                                )
                        })
                })
            {
                let amount = b.actors()[d].max_hp() * repair;
                b.heal_with_options(
                    d,
                    d,
                    amount,
                    HealOptions {
                        ignore_heal_free: true,
                        ..HealOptions::SELF
                    },
                );
            }
        }
    });
    h.on_element_hit.on(0, false, |b, d, e| {
        if b.actors()[d]
            .unit_config::<Device>()
            .is_some_and(|c| matches!(c.kind, DeviceKind::Crab { .. }))
        {
            e.cancel = true;
        }
    });
    h.on_before_status.on(0, false, |b, _, d, e| {
        if b.actors()[d]
            .unit_config::<Device>()
            .is_some_and(|c| matches!(c.kind, DeviceKind::Crab { .. }))
            && matches!(
                e.status,
                Status::Stun
                    | Status::Cold
                    | Status::Freeze
                    | Status::Levitate
                    | Status::Bind
                    | Status::Silence
            )
        {
            e.cancel = true;
        }
    });
    let has_kit =
        |a: &Actor| a.unit_config::<Engineer>().is_some() || a.unit_config::<Device>().is_some();
    super::on_matching_kit_tick(h, has_kit, |b, _, slots| {
        for &i in slots {
            let a = &b.actors()[i];
            if let Some(c) = a.unit_config::<Device>().filter(|_| a.alive).cloned() {
                device_tick(b, i, c);
            } else if a.unit_config::<Engineer>().is_some() {
                recovery(b, i);
            }
        }
    });
}

fn crab_shot(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        Some(source),
        DamageType::Phys,
        amount,
        DamagePath::Ranged,
        AttackType::Normal,
    )
}

#[test]
fn crab_shot_classification() {
    let hit = crab_shot(1, 10.);
    assert_eq!(
        (hit.kind, hit.path, hit.attack_type),
        (DamageType::Phys, DamagePath::Ranged, AttackType::Normal),
    );
}
