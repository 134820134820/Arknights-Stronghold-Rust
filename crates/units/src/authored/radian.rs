use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Attr, Battle, Buff, DamageEvent, DeathReason, Flag, lease_hold, StatusEvent};
use simcore_model::math::hypot;
use std::collections::{BTreeMap, BTreeSet};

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
    prism_at: f64,
}
/// The value of each 鼓舞 buff, with that buff's seq, shared by every kit that grants `inspire*`.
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
    u.kit_config = Some(std::sync::Arc::new(Summoner {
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
    u.kit_config = Some(std::sync::Arc::new(Tower {
        mode,
        link,
        life: n(&d["skill"]["bb"], "attack@projectile_life_time", 0.6),
    }));
    Ok(true)
}
fn pieces(b: &Battle, o: usize) -> Vec<usize> {
    b.ally_indices()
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

/// 鼓舞 keys by stat (ATK, DEF, max HP).
const INSPIRE: [(&str, Attr, Attr, &str); 3] = [
    ("inspire", Attr::AtkPct, Attr::AtkMul, "atkFlat"),
    ("inspire:def", Attr::DefPct, Attr::DefMul, "defFlat"),
    ("inspire:hp", Attr::HpPct, Attr::HpMul, "hpFlat"),
];

/// One 鼓舞 grant: `amount` (= the source's stat × `ratio`) of `stat` on `j` from `o`, held for `duration`.
/// Each stat has one slot whoever gives it, with the ratio as its priority: a live grant of a larger or
/// equal ratio from another source keeps the slot. The flat amount is divided by the recipient's own
/// multipliers so it lands as a final addition.
pub(super) fn inspire(b: &mut Battle, j: usize, ratio: f64, amount: f64, o: usize, stat: usize, duration: f64) {
    let a = &b.actors()[j];
    if !(amount > 0.) || !a.alive || a.hidden || a.content().get::<NoInspire>().is_some() {
        return;
    }
    let (key, pct, mul, flat) = INSPIRE[stat];
    if let Some(old) = a.buffs().iter().find(|v| v.key == key)
        && old.source != Some(o)
        && old.left > 1e-9
        && a.content
            .get::<Grants>()
            .and_then(|g| g.0.get(key))
            .is_some_and(|&(seq, r)| seq == old.seq && r >= ratio)
    {
        return;
    }
    let f = (1. + a.add(pct)).max(0.) * a.mul(mul);
    let mut v = Buff::new(key, json!({(flat):if f>1e-6{amount/f}else{amount}}));
    v.source = Some(o);
    v.left = duration;
    let seq = b.actors()[j].assign_buff_seq(&mut v);
    b.actor_mut(j).put(v);
    b.actor_mut(j)
        .content_mut()
        .get_or_default::<Grants>()
        .0
        .insert(key, (seq, ratio));
}

/// Each target's 鼓舞 amounts (by grant) from its last 1 s check, per aura of an owner.
#[derive(Debug, Default)]
struct Encouraged(BTreeMap<&'static str, BTreeMap<usize, Vec<f64>>>);

/// One frame of a 鼓舞 aura `aura` of `o`: `inside` its targets this frame (None while off), `grants` its
/// (stat, ratio, source stat value). Each target is granted on entry and again every 1 s, with the source's
/// stat at that moment. The amount stays fixed between those checks, and the grant is dropped the frame
/// the target leaves or the aura stops.
pub(super) fn encourage(
    b: &mut Battle,
    o: usize,
    aura: &'static str,
    inside: Option<Vec<usize>>,
    grants: &[(usize, f64, f64)],
) {
    let now = b.time();
    let due = b.pulse_targets(o, aura, now, inside.as_deref().unwrap_or_default(), Cadence::immediate(1.));
    let mut all = std::mem::take(&mut b.actor_mut(o).content_mut().get_or_default::<Encouraged>().0);
    let held = all.entry(aura).or_default();
    held.retain(|j, _| inside.as_ref().is_some_and(|v| v.contains(j)));
    for j in due {
        held.insert(j, grants.iter().map(|&(_, r, x)| r * x).collect());
    }
    for j in 0..b.actors().len() {
        if let Some(amounts) = held.get(&j).cloned() {
            for (&(stat, ratio, _), amount) in grants.iter().zip(amounts) {
                inspire(b, j, ratio, amount, o, stat, lease_hold(b.dt()));
            }
        } else {
            for &(stat, _, _) in grants {
                let key = INSPIRE[stat].0;
                if let Some(seq) = b.actors()[j].buffs().iter().find(|v| v.key == key && v.source == Some(o)).map(|v| v.seq) {
                    b.actor_mut(j).remove_by_seq(seq);
                }
            }
        }
    }
    b.actor_mut(o).content_mut().get_or_default::<Encouraged>().0 = all;
}

/// Talent 2: while she is on the field, her standing towers gain a share of her ATK, DEF and max HP.
fn encourage_towers(b: &mut Battle, o: usize, c: Summoner) {
    let a = &b.actors()[o];
    let on = a.alive && !a.hidden;
    let stats = [a.attack(), a.defense(), a.max_hp()];
    let grants: Vec<(usize, f64, f64)> =
        (0..3).filter(|&k| c.ratios[k] > 0.).map(|k| (k, c.ratios[k], stats[k])).collect();
    let inside = on.then(|| standing(b, o));
    encourage(b, o, "radian:encourage", inside, &grants);
}
// While her skill runs, her towers hold its buff: DEF for S1, ATK for S2 and S3.
fn sync(b: &mut Battle, j: usize, o: usize, c: Summoner) {
    if !b.actors()[j].alive {
        return;
    }
    let key = ["radian:s1:tower", "radian:s2:tower", "radian:s3:tower"][c.mode];
    if c.mode > 0 {
        b.switch_attack_mode(j, usize::from(b.actors()[o].active));
    }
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
// A barrier for the rest of the skill; it absorbs physical, arts and true damage.
fn barrier(b: &mut Battle, j: usize, o: usize, ratio: f64) {
    let a = &b.actors()[o];
    if ratio <= 0. || !a.active || a.time_left() <= 0. || !b.actors()[j].alive {
        return;
    }
    let mut v = Buff::new(BARRIER, Value::Null);
    v.left = a.time_left();
    v.injury.shield_types = Some(&[DamageType::Phys, DamageType::Arts, DamageType::True]);
    v.set_absorption(b.actors()[j].max_hp() * ratio);
    b.actor_mut(j).put(v);
}
// Passes the link on through relay towers; `seen` keeps a tower from being used twice.
fn relay_link(b: &mut Battle, asker: usize, target: usize, seen: &mut BTreeSet<usize>) {
    for j in b.ally_indices().collect::<Vec<_>>() {
        let a = &b.actors()[j];
        let Some(t) = a.unit_config::<Tower>() else {
            continue;
        };
        if t.mode != 2
            || seen.contains(&j)
            || !a.alive
            || cannot_attack(b, j)
            || a.attack_cooldown() > 1e-9
            || a.content().get::<Battery>().is_some_and(|v| b.time() < v.prism_at - 1e-9)
            || !b.in_current_range(j, asker)
            || !acquire_candidates(b, j, None).is_empty()
        {
            continue;
        }
        let sender = b.deployed_ref(j);
        let scale = t.link;
        let from = (a.x, a.y);
        seen.insert(j);
        let ready = b.time() + a.attack_period();
        b.actor_mut(j).content_mut().get_or_default::<Battery>().prism_at = ready;
        b.projectile_from(j, from, asker, 50., true, move |b, _, _, _| {
            let Some(j) = sender.live(b) else { return };
            if b.actors()[target].alive {
                let mut d = b.unit_attack(j).damage(
                    DamageType::Arts, b.actors()[j].attack() * scale,
                    DamagePath::NotApplicable,
                    AttackType::Normal,
                );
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
                && a.overlaps_circle(shot.x, shot.y, 0.5)
        })
        .min_by(|(i, a), (j, b)| {
            hypot(a.x - shot.x, a.y - shot.y)
                .total_cmp(&hypot(b.x - shot.x, b.y - shot.y))
                .then(i.cmp(j))
        })
        .map(|(i, _)| i);
    if let Some(e) = target {
        let mut d = b.unit_attack(j).bind(tower_shot(j, shot.atk));
        d.tags.push("radian:bullet");
        b.deal_damage(e, d);
        true
    } else {
        false
    }
}
fn fly_bullets(b: &mut Battle, j: usize) {
    let dt = b.dt();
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
        let dt = dt.min(s.life);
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
// The tower 赛柯 owns this tick listener, which is installed along with it.
fn install_battery(b: &mut Battle, tower: usize) {
    b.hooks_mut().on_tick.on_owned(tower, 0, false, |b, _| {
        let dt = b.dt();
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
        let cd = a.attack_period();
        let battery = b.actor_mut(j).content_mut().get_or_default::<Battery>();
        battery.cd = (battery.cd - dt).max(0.);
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
        }
    }
}
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, o| {
        if let Some(c) = b.actors()[o].unit_config::<Summoner>().copied() {
            let limit = c.limit;
            b.set_device_stock(o, c.cap, 0.);
            b.set_summon_deploy_limit(o, limit);
            if c.mode != 0 {
                b.set_summon_trigger_areas(o, standing, c.mode == 2, None);
            }
            if c.ratios.iter().any(|&v| v > 0.) {
                b.hooks_mut().on_tick.on_owned(o, 0, false, move |b, _| encourage_towers(b, o, c));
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
        *b.actor_mut(j).content_mut().get_or_default() = Battery::default();
        sync(b, j, o, c);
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
        // Her standing towers retreat when she goes down.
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
    h.on_damage_hit.from_actor(|b, i| b.actors()[i].unit_config::<Tower>().is_some() || b.actors()[i].unit_config::<Summoner>().is_some(), 100, false, |b, j, d| {
        let Some(i) = d.source else { return };
        let a = &b.actors()[i];
        let owner = if a.unit_config::<Tower>().is_some() {
            a.summon_owner()
        } else {
            d.is_attack().then_some(i)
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

fn tower_shot(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        Some(source),
        DamageType::Phys,
        amount,
        DamagePath::Ranged,
        AttackType::Normal,
    )
}

#[test]
fn tower_shot_classification() {
    let hit = tower_shot(1, 10.);
    assert_eq!(
        (hit.kind, hit.path, hit.attack_type),
        (DamageType::Phys, DamagePath::Ranged, AttackType::Normal),
    );
}
