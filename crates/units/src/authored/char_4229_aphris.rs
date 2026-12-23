use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, DamageEvent, TileCoverage};
use simcore_model::{combat::Status, grid::Tile};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_aphris_1", "skchr_aphris_2", "skchr_aphris_3"];
const RELAY: &str = "token_10070_aphris_pc";
const LINK: &str = "aphris:link";
const SAMPLING: &str = "aphris:sampling";
const CHARGE: &str = "aphris:charge";
// The relay's extra reach in tiles, then the aura's refresh interval and buff duration in seconds.
const RELAY_REACH: usize = 2;
const AURA_INTERVAL: f64 = 0.25;
const AURA_LIFE: f64 = 0.4;
const STEP_BUDGET: usize = 8; // most steps run in one tick
const ROWS: i32 = 19; // map grid size
const COLS: i32 = 21;

#[derive(Debug, Clone, Copy)]
enum Mode {
    Continuous,
    Beam {
        scale: f64,
        interval: f64,
    },
    Chaos {
        charge: f64,
        max: Option<usize>,
        slow: f64,
        extra_slow: f64,
        extra_scale: f64,
    },
}

#[derive(Debug, Clone, Copy)]
struct Kit {
    mode: Mode,
    reach: usize,
    link: f64,
    penetration: f64,
}

#[derive(Debug, Clone, Copy)]
struct Relay(f64);

#[derive(Debug, Default)]
struct RelayState {
    kept: bool,
    clear_return: bool,
    deployment: u32,
}

#[derive(Debug, Default)]
struct Path {
    tiles: Vec<Tile>,
    relays: Vec<usize>,
}

#[derive(Debug)]
struct Beam {
    time: f64,
    next: f64,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    u.profile.range_tiles = true;
    let mode = match s.id.as_str() {
        "skchr_aphris_1" => {
            s.kind = SkillKind::Toggle;
            s.rule = SkillTrigger::SpFull;
            push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
            Mode::Continuous
        }
        "skchr_aphris_2" => {
            s.attack.no_attack = true;
            Mode::Beam {
                scale: n(bb, "atk_scale", 0.),
                interval: n(bb, "interval", 0.5),
            }
        }
        "skchr_aphris_3" => {
            let max = n(bb, "attack@max_times", 1.);
            s.kind = SkillKind::Ammo;
            // Each shot counts as it is fired, but the skill ends only once the current cast is over.
            s.finish_ammo_cycle = true;
            s.ammo = n(bb, "attack@trigger_time", 20.).floor().max(1.) as usize;
            push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(
                &mut s.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
            s.attack.enabled = true;
            s.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
            Mode::Chaos {
                charge: n(bb, "charge_time", 0.),
                max: (max >= 0.).then_some(max as usize),
                slow: n(bb, "attack@origin_sluggish", 0.),
                extra_slow: n(bb, "attack@extra_sluggish", 0.),
                extra_scale: n(bb, "attack@extra_atk_scale", 0.),
            }
        }
        _ => return Err("invalid Aphris skill".into()),
    };
    let reach = u
        .range
        .iter()
        .filter_map(|&[r, c]| (r == 0 && c > 0).then_some(c as usize))
        .max()
        .unwrap_or(0);
    u.kit_config = Some(Rc::new(Kit {
        mode,
        reach,
        link: n(t0, "atk", 0.),
        penetration: n(t1, "magic_resist_penetrate_fixed", 0.),
    }));
    u.board_token = Some(|_, token, def| {
        if token.id != RELAY {
            return Ok(false);
        }
        let life = def["talents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["bb"]["duration"].as_f64())
            .last()
            .unwrap_or(0.);
        token.kit_config = Some(Rc::new(Relay(life)));
        token.profile.no_attack = true;
        Ok(true)
    });
    Ok(())
}

fn cfg(b: &Battle, unit: usize) -> Option<Kit> {
    b.actors()[unit].unit_config::<Kit>().copied()
}

fn live(b: &Battle, unit: usize) -> bool {
    b.actors()[unit].alive && !b.actors()[unit].hidden
}

fn owned_relays(b: &Battle, unit: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| (a.key() == RELAY && a.summon_owner() == Some(unit)).then_some(i))
        .collect()
}

fn path(b: &Battle, unit: usize, beam: bool, reach: usize) -> Path {
    let mut pos = b.actors()[unit].tile();
    let front = b.actors()[unit].front_tile();
    let mut dir = (front.0 - pos.0, front.1 - pos.1);
    let mut path = Path {
        tiles: vec![pos],
        relays: Vec::new(),
    };
    let mut reach = if beam { usize::MAX } else { reach };
    while path.tiles.len() <= reach {
        pos = (pos.0 + dir.0, pos.1 + dir.1);
        if !(0..ROWS).contains(&pos.0) || !(0..COLS).contains(&pos.1) || path.tiles.contains(&pos) {
            break;
        }
        path.tiles.push(pos);
        if let Some(j) = b.ally_occupying_tile(pos) {
            let a = &b.actors()[j];
            if a.key() == RELAY && a.summon_owner() == Some(unit) {
                reach = reach.saturating_add(RELAY_REACH);
                path.relays.push(path.tiles.len() - 1);
            } else if !beam || !a.is_operator() {
                continue;
            }
            let front = a.front_tile();
            dir = (front.0 - pos.0, front.1 - pos.1);
        }
    }
    path
}

fn relative_grid(b: &Battle, unit: usize, p: &Path) -> Range {
    let a = &b.actors()[unit];
    let (y, x) = a.tile();
    let dir = a.direction();
    p.tiles
        .iter()
        .map(|&(r, c)| {
            let (r, c) = (r - y, c - x);
            match dir {
                "UP" => [-c, r],
                "DOWN" => [c, -r],
                "LEFT" => [-r, -c],
                _ => [r, c],
            }
        })
        .collect()
}

fn beam_grid(b: &Battle, unit: usize) -> Range {
    relative_grid(b, unit, &path(b, unit, true, 0))
}

fn refresh_path(b: &mut Battle, unit: usize, c: Kit) {
    if !live(b, unit) {
        return;
    }
    let beam = b.actors()[unit].active && matches!(c.mode, Mode::Beam { .. });
    let next = path(b, unit, beam, c.reach);
    b.set_base_attack_grid(unit, relative_grid(b, unit, &next));
    b.actor_mut(unit).content_mut().insert(next);
}

fn relay_arrived(b: &mut Battle, relay: usize, owner: usize, c: Kit, life: f64) {
    if !b.actors()[relay]
        .buffs
        .iter()
        .any(|v| v.key == "aphris:relayAbnormal")
    {
        let mut abnormal = Buff::new("aphris:relayAbnormal", Value::Null);
        abnormal.flags = json!({"invulnerable":true,"isolated":true,"noHeal":true});
        abnormal.persist = true;
        b.actor_mut(relay).put(abnormal);
    }
    let kept = b.actors()[owner].active && !matches!(c.mode, Mode::Beam { .. });
    let state = b
        .actor_mut(relay)
        .content_mut()
        .get_or_default::<RelayState>();
    state.kept = kept;
    state.deployment += 1;
    let deployment = state.deployment;
    if life > 0. {
        b.after_effect(life, false, move |b| {
            if b.actors()[relay]
                .content()
                .get::<RelayState>()
                .is_some_and(|s| !s.kept && s.deployment == deployment)
            {
                b.withdraw_token(relay);
            }
        });
    }
}

fn withdraw(b: &mut Battle, unit: usize, clear: bool) {
    for relay in owned_relays(b, unit) {
        if b.actors()[relay].alive {
            b.actor_mut(relay)
                .content_mut()
                .get_or_default::<RelayState>()
                .clear_return = clear;
            b.withdraw_token(relay);
        } else if clear {
            b.ready_hand_token(relay);
        }
    }
}

fn toggle_link(b: &mut Battle, unit: usize, link: f64) {
    if link == 0. {
        return;
    }
    let want = live(b, unit) && owned_relays(b, unit).iter().any(|&i| b.actors()[i].alive);
    let has = b.actors()[unit].buffs.iter().any(|v| v.key == LINK);
    if want && !has {
        b.actor_mut(unit)
            .put(Buff::new(LINK, json!({"atkPct":link})));
    } else if !want && has {
        b.actor_mut(unit).remove(LINK);
    }
}

fn sample(b: &mut Battle, unit: usize, v: f64) -> bool {
    if live(b, unit) {
        for i in allies_for(b, unit) {
            let a = &b.actors()[i];
            if !a.is_operator()
                || !b.range_tiles_of(unit).any(|p| p == a.tile())
                || a.buffs.iter().any(|buff| {
                    buff.key == SAMPLING
                        && buff.source != Some(unit)
                        && n(buff.mods(), "resIgnoreFlat", 0.) > v
                        && buff.left > 0.05
                })
            {
                continue;
            }
            let mut buff = Buff::new(SAMPLING, json!({"resIgnoreFlat":v}));
            buff.source = Some(unit);
            buff.left = AURA_LIFE;
            b.actor_mut(i).put(buff);
        }
    }
    true
}

fn skill_damage(b: &mut Battle, unit: usize, enemy: usize, scale: f64, tag: &'static str) {
    let mut hit = DamageEvent::new(Some(unit), DamageType::Arts, b.actors()[unit].s.atk * scale);
    hit.is_skill = true;
    hit.tags = vec!["skill", tag];
    b.deal_damage(enemy, hit);
}

fn pulse_beam(b: &mut Battle, unit: usize, scale: f64, interval: f64) {
    if interval <= 0. {
        return;
    }
    let Some(beam) = b.actor_mut(unit).content_mut().get_mut::<Beam>() else {
        return;
    };
    beam.time += DT;
    let mut pulses = 0;
    while beam.time >= beam.next - 1e-6 && pulses < STEP_BUDGET {
        beam.next += interval;
        pulses += 1;
    }
    for _ in 0..pulses {
        if !b.actors()[unit].alive || !b.actors()[unit].active {
            break;
        }
        beam_hit(b, unit, scale);
    }
}

fn beam_hit(b: &mut Battle, unit: usize, scale: f64) {
    let tiles: Vec<_> = b.range_tiles_of(unit).collect();
    for enemy in b.enemies_on_tiles(&tiles, TileCoverage::Occupied, true) {
        skill_damage(b, unit, enemy, scale, "aphris:beam");
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, unit| {
        let Some(c) = cfg(b, unit) else { return };
        if c.penetration > 0. {
            b.every_owned_effect(unit, AURA_INTERVAL, true, move |b| {
                sample(b, unit, c.penetration)
            });
        }
        if matches!(c.mode, Mode::Beam { .. }) {
            b.set_dynamic_skill_grid(unit, beam_grid);
        }
    });
    h.on_battle_start.on(0, false, |b| {
        for i in 0..b.actors().len() {
            if let Some(c) = cfg(b, i) {
                toggle_link(b, i, c.link);
            }
        }
    });
    h.on_deploy.on(0, false, |b, unit, _| {
        if let Some(c) = cfg(b, unit) {
            toggle_link(b, unit, c.link);
        }
        if let Some(Relay(life)) = b.actors()[unit].unit_config::<Relay>().copied()
            && let Some((owner, c)) = summon_owner_config::<Kit>(b, unit)
        {
            relay_arrived(b, unit, owner, *c, life);
        }
        if !b.actors()[unit].is_enemy() {
            for owner in 0..b.actors().len() {
                if let Some(c) = cfg(b, owner) {
                    refresh_path(b, owner, c);
                }
            }
        }
    });
    h.on_death.on(-10, false, |b, unit| {
        if cfg(b, unit).is_some() {
            withdraw(b, unit, false);
        } else if let Some(u) = b.actors()[unit]
            .unit_content()
            .filter(|_| b.actors()[unit].unit_config::<Relay>().is_some())
        {
            let delay = u.stats.respawn_time;
            let state = b
                .actor_mut(unit)
                .content_mut()
                .get_or_default::<RelayState>();
            let clear = std::mem::take(&mut state.clear_return);
            b.respawn_hand_token_after(unit, delay);
            if let Some(owner) = b.actors()[unit].summon_owner() {
                b.queue_summon_stock(owner, 1.);
            }
            if clear {
                b.ready_hand_token(unit);
            }
        }
        if !b.actors()[unit].is_enemy() {
            for owner in 0..b.actors().len() {
                if owner != unit
                    && let Some(c) = cfg(b, owner)
                {
                    refresh_path(b, owner, c);
                }
            }
        }
    });
    h.install_unit.on(0, false, |b, unit| {
        if cfg(b, unit).is_some() {
            b.hooks_mut().on_tick.on_owned(unit, 0, false, |b, _| {
                if let Some(i) = b.hook_owner()
                    && let Some(c) = cfg(b, i)
                {
                    toggle_link(b, i, c.link);
                    refresh_path(b, i, c);
                }
            });
        }
    });
    h.on_skill_open.on(0, false, |b, unit, _| {
        let Some(c) = cfg(b, unit) else { return };
        match c.mode {
            Mode::Continuous => {
                for relay in owned_relays(b, unit) {
                    if b.actors()[relay].alive {
                        b.actor_mut(relay)
                            .content_mut()
                            .get_or_default::<RelayState>()
                            .kept = true;
                    }
                }
            }
            // the beam waits for its spell
            Mode::Beam { .. } => b.actor_mut(unit).content_mut().insert(Beam {
                time: 0.,
                next: f64::INFINITY,
            }),
            Mode::Chaos { charge, .. } => {
                if charge > 0. {
                    let mut buff = Buff::new(CHARGE, Value::Null);
                    // The mode change comes 2 frames after the charge time.
                    buff.left = charge + 2. * DT;
                    buff.flags = json!({"disarm":true});
                    b.actor_mut(unit).put(buff);
                }
                withdraw(b, unit, true);
            }
        }
    });
    h.on_skill_start.on(0, false, |b, unit, _| {
        if let Some(c) = cfg(b, unit) {
            refresh_path(b, unit, c);
        }
    });
    // S2 hits when the cast fires and every interval after.
    h.on_skill_spell.on(0, false, |b, unit, _| {
        if let Some(Kit {
            mode: Mode::Beam { scale, interval },
            ..
        }) = cfg(b, unit)
        {
            beam_hit(b, unit, scale);
            b.actor_mut(unit).content_mut().insert(Beam { time: 0., next: interval });
        }
    });
    h.on_skill_tick.on_kit::<Kit>(|b, unit, _| {
        if let Some(Kit {
            mode: Mode::Beam { scale, interval },
            ..
        }) = cfg(b, unit)
        {
            pulse_beam(b, unit, scale, interval);
        }
    });
    h.on_before_attack.on(0, false, |b, unit, targets, _, _| {
        if cfg(b, unit).is_some() && b.actors()[unit].buffs.iter().any(|v| v.key == CHARGE) {
            targets.clear();
        }
    });
    h.on_main_attack_hit.on(0, false, |b, unit, enemy, hit| {
        let Some(Kit {
            mode:
                Mode::Chaos {
                    max,
                    slow,
                    extra_slow,
                    extra_scale,
                    ..
                },
            ..
        }) = cfg(b, unit)
        else {
            return;
        };
        if !hit.is_skill() || !b.actors()[enemy].is_enemy() || !b.actors()[enemy].alive {
            return;
        }
        let (x, y) = b.actors()[enemy].position();
        let p = ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32);
        let through = b.actors()[unit]
            .content()
            .get::<Path>()
            .and_then(|path| {
                path.tiles
                    .iter()
                    .position(|&origin| origin == p)
                    .map(|index| path.relays.iter().filter(|&&relay| relay < index).count())
            })
            .unwrap_or(0);
        let count = max.map_or(through, |m| m.min(through));
        let duration = slow + extra_slow * count as f64;
        if duration > 0. {
            b.status(unit, enemy, Status::Sluggish, duration);
        }
        for _ in 0..count {
            if !b.actors()[enemy].alive || extra_scale <= 0. {
                break;
            }
            skill_damage(b, unit, enemy, extra_scale, "aphris:relay");
        }
    });
    // S3's ending effect runs before the skill's modifiers are removed.
    h.on_before_skill_cleanup.on(0, false, |b, unit| {
        if let Some(Kit {
            mode: Mode::Chaos { .. },
            ..
        }) = cfg(b, unit)
        {
            b.actor_mut(unit).remove(CHARGE);
            withdraw(b, unit, true);
        }
    });
    // Rebuild the path now that the skill is over.
    h.on_skill_end.on(0, false, |b, unit, _| {
        if let Some(c) = cfg(b, unit) {
            refresh_path(b, unit, c);
        }
    });
}
