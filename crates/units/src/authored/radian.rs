use super::*;
use serde_json::json;
use simcore_engine::engine::{Attr, Battle, Buff, DT, DamageEvent, DeathReason, Flag, StatusEvent};
use simcore_model::math::hypot;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

pub(super) const SKILLS: &[&str] = &["skchr_radian_1", "skchr_radian_2", "skchr_radian_3"];
const TOWERS: [&str; 3] = [
    "token_10051_radian_tower1",
    "token_10052_radian_tower2",
    "token_10053_radian_tower3",
];
const BARRIER: &str = "radian:s1:barrier";
#[derive(Debug, Clone, Copy)]
struct Summoner {
    mode: usize,
    charge: f64,
    cap: f64,
    limit: usize,
    gain: f64,
    ratios: [f64; 3],
    buff: f64,
    barrier: f64,
    slow: f64,
    fragile: f64,
    duration: f64,
}
#[derive(Debug, Clone, Copy)]
struct Tower {
    mode: usize,
    life: f64,
    link: f64,
}
#[derive(Debug)]
struct Bullet {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    life: f64,
    atk: f64,
}
#[derive(Debug, Default)]
struct Battery {
    cd: f64,
    bullets: Vec<Bullet>,
}
/// A 鼓舞 buff's own `data: {src, val}` (by the buff's seq), shared by every kit that grants `inspire*`.
#[derive(Debug, Default)]
pub(super) struct Grants(pub(super) BTreeMap<&'static str, (u64, f64)>);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let mode = skill_index(SKILLS, &k.id).ok_or_else(|| format!("unknown kit skill {}", k.id))?;
    let bb = &d["skill"]["bb"];
    let t = |i: usize| {
        d["baseTalents"]
            .get(i)
            .unwrap_or(&d["namedTalents"][i]["bb"])
    };
    let charge = n(t(0), "cnt", 0.).floor().max(0.);
    let spec = &d["summonDeckStats"][TOWERS[mode]];
    let limit = n(spec, "deployLimit", 1.);
    let buff = n(bb, if mode == 0 { "def" } else { "atk" }, 0.);
    k.kind = SkillKind::Duration;
    push_mod(
        &mut k.mods,
        if mode == 0 { "defPct" } else { "atkPct" },
        buff,
    );
    u.kit_config = Some(Rc::new(Summoner {
        mode,
        charge,
        cap: n(spec, "deckStack", charge),
        limit: if limit > 0. {
            limit as usize
        } else {
            usize::MAX
        },
        gain: n(bb, "cnt", 1.),
        ratios: [
            n(t(1), "atk", 0.),
            n(t(1), "def", 0.),
            n(t(1), "max_hp", 0.),
        ],
        buff,
        barrier: n(bb, "hp_ratio", 0.),
        slow: n(bb, "sluggish", 0.),
        fragile: n(bb, "damage_scale", 1.) - 1.,
        duration: n(bb, "weak[magic][limit]", 0.),
    }));
    u.board_token = Some(tower_kit);
    Ok(())
}
fn tower_kit(_: &UnitContent, u: &mut UnitContent, d: &Value) -> Result<bool, String> {
    let Some(mode) = TOWERS.iter().position(|&id| id == u.id) else {
        return Ok(false);
    };
    u.skill = None;
    if mode == 1 {
        u.profile.no_attack = true;
        u.install_owned_hooks = Some(install_battery);
    }
    u.initial_token_flags
        .after
        .push(("radian:tower:abnormal", json!({"noHeal":true})));
    let link = d["talents"]
        .as_array()
        .and_then(|t| t.iter().find_map(|v| v["bb"]["prism_atk_scale"].as_f64()))
        .unwrap_or(1.);
    u.kit_config = Some(Rc::new(Tower {
        mode,
        link,
        life: n(&d["skill"]["bb"], "attack@projectile_life_time", 0.6),
    }));
    Ok(true)
}
fn pieces(b: &Battle, o: usize) -> Vec<usize> {
    (0..b.operator_count())
        .filter(|&j| {
            b.actors()[j].summon_owner() == Some(o)
                && b.actors()[j].unit_config::<Tower>().is_some()
        })
        .collect()
}
fn standing(b: &Battle, o: usize) -> Vec<usize> {
    pieces(b, o)
        .into_iter()
        .filter(|&j| b.actors()[j].alive)
        .collect()
}
#[derive(Debug)]
pub(super) struct NoInspire;

pub(super) fn inspire(b: &mut Battle, j: usize, val: f64, o: usize, stat: usize, duration: f64) {
    let a = &b.actors()[j];
    if !(val > 0.) || !a.alive || a.hidden || a.content().get::<NoInspire>().is_some() {
        return;
    }
    let (key, pct, mul, flat) = [
        ("inspire", Attr::AtkPct, Attr::AtkMul, "atkFlat"),
        ("inspire:def", Attr::DefPct, Attr::DefMul, "defFlat"),
        ("inspire:hp", Attr::HpPct, Attr::HpMul, "hpFlat"),
    ][stat];
    if let Some(old) = a.buffs().iter().find(|v| v.key == key)
        && old.source != Some(o)
        && old.left > 0.1
        && a.content
            .get::<Grants>()
            .and_then(|g| g.0.get(key))
            .is_some_and(|&(seq, n)| seq == old.seq && n > val)
    {
        return;
    }
    let f = (1. + a.add(pct)).max(0.) * a.mul(mul);
    let mut v = Buff::new(key, json!({(flat):if f>1e-6{val/f}else{val}}));
    v.source = Some(o);
    v.left = duration;
    let seq = b.actors()[j].assign_buff_seq(&mut v);
    b.actor_mut(j).put(v);
    b.actor_mut(j)
        .content_mut()
        .get_or_default::<Grants>()
        .0
        .insert(key, (seq, val));
}
fn inspire_one(b: &mut Battle, j: usize, o: usize, c: Summoner) {
    let a = &b.actors()[o];
    if !a.alive {
        return;
    }
    let stats = [a.attack(), a.defense(), a.max_hp()];
    for (stat, x) in stats.into_iter().enumerate() {
        inspire(b, j, x * c.ratios[stat], o, stat, 1.25);
    }
}
fn sync(b: &mut Battle, j: usize, o: usize, c: Summoner) {
    if !b.actors()[j].alive {
        return;
    }
    let key = ["radian:s1:tower", "radian:s2:tower", "radian:s3:tower"][c.mode];
    let mods = json!({(if c.mode==0{"defPct"}else{"atkPct"}):c.buff});
    if b.actors()[o].active {
        if !b.actors()[j]
            .buffs()
            .iter()
            .any(|v| v.key == key && v.mods() == &mods)
        {
            b.actor_mut(j).put(Buff::new(key, mods));
        }
    } else {
        b.actor_mut(j).remove(key);
    }
}
fn barrier(b: &mut Battle, j: usize, o: usize, ratio: f64) {
    let a = &b.actors()[o];
    if ratio <= 0. || !a.active || a.time_left <= 0. || !b.actors()[j].alive {
        return;
    }
    let mut v = Buff::new(BARRIER, Value::Null);
    v.left = a.time_left;
    v.injury.shield_types = Some(&[DamageType::Phys, DamageType::Arts, DamageType::True]);
    v.set_absorption(b.actors()[j].max_hp() * ratio);
    b.actor_mut(j).put(v);
}
fn relay_link(b: &mut Battle, asker: usize, target: usize, seen: &mut BTreeSet<usize>) {
    for j in 0..b.operator_count() {
        let a = &b.actors()[j];
        let Some(t) = a.unit_config::<Tower>() else {
            continue;
        };
        if t.mode != 2
            || seen.contains(&j)
            || !a.alive
            || a.flag(Flag::Stun)
            || a.flag(Flag::Disarm)
            || a.attack_cooldown() > 1e-9
            || !b.in_current_range(j, asker)
            || !acquire_candidates(b, j, None).is_empty()
        {
            continue;
        }
        let atk = a.attack() * t.link;
        let from = (a.x, a.y);
        seen.insert(j);
        b.actor_mut(j).start_attack_interval();
        b.projectile_from(j, from, asker, 50., true, move |b, _, _, _| {
            if b.actors()[target].alive {
                let mut d = DamageEvent::new(Some(j), DamageType::Arts, atk);
                d.is_attack = true;
                d.tags.push("radian:link");
                b.deal_damage(target, d);
            }
        });
        relay_link(b, j, target, seen);
    }
}
fn fire_volley(b: &mut Battle, j: usize, active: bool, t: Tower) {
    let a = &b.actors()[j];
    let (x, y, atk) = (a.x, a.y, a.attack());
    let (vx, vy) = match a.dir.as_str() {
        "LEFT" => (-5., 0.),
        "UP" => (0., 5.),
        "DOWN" => (0., -5.),
        _ => (5., 0.),
    };
    let offsets = if active {
        &[(0., 0.), (-0.2, 0.2), (0.2, -0.2)][..]
    } else {
        &[(0., 0.)][..]
    };
    let battery = b.actor_mut(j).content_mut().get_or_default::<Battery>();
    for &(dx, dy) in offsets {
        battery.bullets.push(Bullet {
            x: x + dx,
            y: y + dy,
            vx,
            vy,
            life: if active { t.life } else { 0.6 },
            atk,
        });
    }
}
fn bullet_hit(b: &mut Battle, j: usize, shot: &Bullet) -> bool {
    let target = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.is_area_target()
                && !a.stealthed()
                && !a.is_flying()
                && a.body_near(shot.x, shot.y, 0.5)
        })
        .min_by(|(i, a), (j, b)| {
            hypot(a.x - shot.x, a.y - shot.y)
                .total_cmp(&hypot(b.x - shot.x, b.y - shot.y))
                .then(i.cmp(j))
        })
        .map(|(i, _)| i);
    if let Some(e) = target {
        let mut d = DamageEvent::new(Some(j), DamageType::Phys, shot.atk);
        d.is_attack = true;
        d.tags.push("radian:bullet");
        b.deal_damage(e, d);
        true
    } else {
        false
    }
}
fn fly_bullets(b: &mut Battle, j: usize) {
    let mut shots = std::mem::take(
        &mut b
            .actor_mut(j)
            .content_mut()
            .get_or_default::<Battery>()
            .bullets,
    );
    shots.retain_mut(|s| {
        if bullet_hit(b, j, s) {
            return false;
        }
        let dt = DT.min(s.life);
        s.x += s.vx * dt;
        s.y += s.vy * dt;
        s.life -= dt;
        !bullet_hit(b, j, s) && s.life > 1e-9
    });
    b.actor_mut(j)
        .content_mut()
        .get_or_default::<Battery>()
        .bullets = shots;
}
// towerKit.install: 赛柯's tick listener is its own (owner: the tower), installed with its kit.
fn install_battery(b: &mut Battle, tower: usize) {
    b.hooks_mut().on_tick.on_owned(tower, 0, false, |b, _| {
        let j = b.hook_owner().unwrap();
        let Some(t) = b.actors()[j]
            .unit_config::<Tower>()
            .copied()
            .filter(|t| t.mode == 1)
        else {
            return;
        };
        fly_bullets(b, j);
        let a = &b.actors()[j];
        if !a.alive || a.flag(Flag::Stun) {
            return;
        }
        let Some(o) = a.summon_owner() else { return };
        let disarmed = a.flag(Flag::Disarm);
        let cd = a.interval();
        let battery = b.actor_mut(j).content_mut().get_or_default::<Battery>();
        battery.cd = (battery.cd - DT).max(0.);
        if !disarmed && battery.cd <= 1e-9 {
            battery.cd = cd;
            fire_volley(b, j, b.actors()[o].active, t);
        }
    });
}
fn skill_change(b: &mut Battle, o: usize) {
    if let Some(c) = b.actors()[o].unit_config::<Summoner>().copied() {
        for j in standing(b, o) {
            sync(b, j, o, c);
            inspire_one(b, j, o, c);
        }
    }
}
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, o| {
        if let Some(c) = b.actors()[o].unit_config::<Summoner>().copied() {
            b.set_device_stock(o, c.cap, 0., true);
            if c.mode != 0 {
                b.set_summon_trigger_areas(o, standing, c.mode == 2, None);
            }
            if c.ratios.iter().any(|&v| v > 0.) {
                b.every_owned_effect(o, 1., false, move |b| {
                    for j in standing(b, o) {
                        inspire_one(b, j, o, c);
                    }
                    true
                });
            }
        }
    });
    h.on_deploy.on(100, false, |b, o, _| {
        if let Some(c) = b.actors()[o].unit_config::<Summoner>() {
            b.recharge_devices(o, c.charge);
        }
    });
    h.on_deploy.on(0, false, |b, j, _| {
        if b.actors()[j].unit_config::<Tower>().is_none() {
            return;
        }
        let Some((o, &c)) = summon_owner_config::<Summoner>(b, j) else {
            return;
        };
        b.actor_mut(j).content_mut().get_or_default::<Battery>().cd = 0.;
        sync(b, j, o, c);
        inspire_one(b, j, o, c);
        if c.mode == 0 {
            barrier(b, j, o, c.barrier);
        }
    });
    h.on_death.on(-10, false, |b, j| {
        if b.actors()[j].unit_config::<Tower>().is_some() {
            let Some((_, c)) = summon_owner_config::<Summoner>(b, j) else {
                return;
            };
            b.wait_for_summon_deck(j, c.limit);
        }
    });
    h.on_death.on(50, false, |b, o| {
        if b.actors()[o].unit_config::<Summoner>().is_some() {
            for j in standing(b, o) {
                b.retreat(j, DeathReason::Retreat, false, false);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, o, _| {
        if let Some(c) = b.actors()[o].unit_config::<Summoner>().copied() {
            b.recharge_devices(o, c.gain);
            if c.mode == 0 {
                barrier(b, o, o, c.barrier);
                for j in standing(b, o) {
                    barrier(b, j, o, c.barrier);
                }
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, o| {
        if b.actors()[o]
            .unit_config::<Summoner>()
            .is_some_and(|c| c.mode == 0)
        {
            b.actor_mut(o).remove(BARRIER);
            for j in pieces(b, o) {
                b.actor_mut(j).remove(BARRIER);
            }
        }
    });
    h.on_skill_start.on(0, false, |b, o, _| skill_change(b, o));
    h.on_skill_end.on(0, false, |b, o, emit| {
        if emit {
            skill_change(b, o);
        }
    });
    h.on_attack.on(0, false, |b, j, ts, _, _| {
        if b.actors()[j]
            .unit_config::<Tower>()
            .is_some_and(|t| t.mode == 2)
            && let Some(&e) = ts
                .iter()
                .find(|&&e| b.actors()[e].is_enemy() && b.actors()[e].alive)
        {
            relay_link(b, j, e, &mut BTreeSet::from([j]));
        }
    });
    h.on_damage_hit.on(100, false, |b, j, d| {
        let Some(i) = d.source else { return };
        let a = &b.actors()[i];
        let owner = if a.unit_config::<Tower>().is_some() {
            a.summon_owner()
        } else {
            d.is_attack.then_some(i)
        };
        let Some(o) = owner else { return };
        let Some(c) = b.actors()[o].unit_config::<Summoner>().copied() else {
            return;
        };
        if c.mode != 2
            || !b.actors()[o].active
            || !b.actors()[j].is_enemy()
            || !b.actors()[j].alive
            || d.kind == DamageType::Element
        {
            return;
        }
        if c.slow > 0. {
            b.status(i, j, Status::Sluggish, c.slow);
        }
        if c.fragile > 0. && c.duration > 0. {
            let mut e = StatusEvent::new(Status::ArtsFragile, c.duration);
            e.value = Some(c.fragile);
            b.apply_status(Some(i), j, e);
        }
    });
}
