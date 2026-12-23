use super::*;
use serde_json::{Map, json};
use simcore_engine::engine::{AttackType, Battle, Buff, DT, DamageEvent, Flag, hooks::Hooks};
use simcore_model::{
    grid::{Grid, Tile},
    math::hypot,
};
use std::{collections::BTreeSet, rc::Rc};

const S1: &str = "skchr_thorn2_1";
const S2: &str = "skchr_thorn2_2";
const S3: &str = "skchr_thorn2_3";
const IV: f64 = 0.25;
const HOLD: f64 = 0.5;
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Debug)]
struct Thorn {
    extend: f64,
    road: usize,
    ally_speed: f64,
    ally_road: f64,
    enemy_speed: f64,
    enemy_road: f64,
    sp: f64,
    duration: f64,
    radius: f64,
    growth: f64,
    speed: f64,
    heal_taken: f64,
    regen_taken: f64,
    regen: f64,
    def: f64,
    anchors: usize,
    interval: f64,
    steps: f64,
    arts: [f64; 3],
    sea_atk: [f64; 3],
    sea_def: [f64; 3],
    sea_res: [f64; 3],
}

#[derive(Debug)]
enum Kind {
    Guard(Tile, u32),
    Tide(f64, f64, u32),
    Sea(usize),
}

#[derive(Debug)]
struct Zone {
    kind: Kind,
    x: f64,
    y: f64,
    elapsed: f64,
    acc: f64,
    duration: f64,
}

#[derive(Debug, Default)]
struct Zones {
    zones: Vec<Zone>,
    seq: u32,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let sd = &d["skill"];
    let bb = &sd["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tm = &d["moduleTalents"];
    let v = |key, fallback| n(bb, key, fallback);
    let ramp = |base, step, cap| [v(base, 0.), v(step, 0.), v(cap, 0.)];
    let atk = n(t0, "atk", 0.);
    if atk != 0. {
        unit.talents.push(Talent::Permanent {
            key: "thorn2:mind".into(),
            mods: vec![("atkPct".into(), atk)],
        });
    }
    skill.kind = instant_kind(skill.charges);
    if skill.id == S1 {
        skill.rule = SkillTrigger::SpFull;
    } else if skill.id == S2 {
        skill.ally_targets = Some(true);
    } else if skill.id == S3 {
        if let Some(range) = grid(&sd["rangeGrid"]) {
            unit.range = range;
        }
    }
    // S2 on enemies: the flat and the by-max-HP regeneration
    // are both scaled by factors from the skill blackboard.
    // The engine keeps one regeneration total, so both scalers must agree.
    let regen_taken = if skill.id == S2 {
        let flat = 1. + need(bb, "hp_recovery_per_sec", &unit.id)?;
        if flat != 1. + need(bb, "hp_recovery_per_sec_by_max_hp_ratio", &unit.id)? {
            return Err(format!("{}: S2 must scale flat and by-max-HP regeneration equally", unit.id));
        }
        flat
    } else {
        1. + v("hp_recovery_per_sec", 0.)
    };
    unit.kit_config = Some(Rc::new(Thorn {
        extend: n(t0, "projectile_extend", 0.).min(n(t0, "projectile_extend_max", f64::INFINITY)),
        road: n(t1, "cnt", 6.) as usize,
        ally_speed: n(t1, "attack_speed_ally", 0.),
        ally_road: n(t1, "attack_speed_ally_extra", 0.),
        enemy_speed: n(t1, "attack_speed_enemy", 0.),
        enemy_road: n(t1, "attack_speed_enemy_extra", 0.),
        sp: n(tm, "sp_recovery_per_sec", 0.),
        duration: v(
            "projectile_delay_time",
            if skill.id == S1 {
                6.
            } else if skill.id == S3 {
                19.
            } else {
                v("remaining_time", 12.)
            },
        ),
        radius: v("projectile_range", 1.1),
        growth: v("value", 0.),
        speed: v("projectile_move_speed", 0.),
        heal_taken: v("heal_scale", 1.).max(0.),
        regen_taken: regen_taken.max(0.),
        regen: if skill.id == S1 {
            v("hp_recovery_per_sec_ratio", 0.)
        } else {
            v("hp_recovery_per_sec_ratio_chr", 0.)
        },
        def: v("def", 0.),
        anchors: v("max_target_token", 3.).max(1.) as usize,
        interval: v("interval", 1.).max(0.1),
        steps: v("max_stack_cnt", 15.).max(0.),
        arts: ramp("atk_scale", "atk_scale_per_interval", "max_atk_scale"),
        sea_atk: ramp("atk", "atk_per_interval", "max_atk"),
        sea_def: ramp("def", "def_per_interval", "max_def"),
        sea_res: ramp(
            "magic_resistance",
            "magic_resistance_per_interval",
            "max_magic_resistance",
        ),
    }));
    unit.install_owned_hooks = Some(install_timers);
    Ok(())
}

fn allies(b: &Battle, i: usize) -> impl Iterator<Item = usize> + '_ {
    b.actors()
        .iter()
        .enumerate()
        .filter(move |&(j, a)| {
            !a.is_enemy()
                && a.alive
                && !a.hidden
                && !a.device
                && (i == j || !a.flag(Flag::Isolated))
        })
        .map(|(j, _)| j)
}

fn tide_foes(b: &Battle, x: f64, y: f64, radius: f64) -> impl Iterator<Item = usize> + '_ {
    b.actors()
        .iter()
        .enumerate()
        .filter(move |(_, a)| a.is_area_target() && !a.stealthed() && a.overlaps_circle(x, y, radius))
        .map(|(j, _)| j)
}

fn apply(b: &mut Battle, target: usize, key: &str, span: f64, mods: Value, source: Option<usize>) {
    let mut buff = Buff::new(key, mods);
    buff.left = span;
    buff.source = source;
    b.actor_mut(target).put(buff);
}

fn roads(grid: &Grid, (r, c): Tile) -> usize {
    if !grid.ground_terrain((r, c)) {
        return 0;
    }
    let run = |dr, dc| {
        (1..)
            .take_while(|d| grid.ground_terrain((r + dr * d, c + dc * d)))
            .count()
    };
    1 + (run(0, 1) + run(0, -1)).max(run(1, 0) + run(-1, 0))
}

fn vision(b: &mut Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    if !a.alive {
        return true;
    }
    let c = a.unit_config::<Thorn>().unwrap();
    let eligible: BTreeSet<_> = allies(b, i).collect();
    let buffs: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(j, a)| {
            let (base, extra) = if eligible.contains(&j) {
                (c.ally_speed, c.ally_road)
            } else if a.is_enemy() && a.alive && !a.hidden {
                (c.enemy_speed, c.enemy_road)
            } else {
                return None;
            };
            let amount = base
                + if roads(b.battlefield(), a.tile()) >= c.road {
                    extra
                } else {
                    0.
                };
            (amount != 0.).then_some((j, amount))
        })
        .collect();
    for (j, amount) in buffs {
        apply(b, j, "thorn2:vision", HOLD, json!({"aspd":amount}), None);
    }
    true
}

fn start(b: &mut Battle, i: usize, skill: &str) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Thorn>() else {
        return;
    };
    let nearby: Vec<_> = allies(b, i).filter(|&j| b.in_current_range(i, j)).collect();
    let duration = c.duration
        + if nearby
            .iter()
            .any(|&j| i != j && b.actors()[j].is_operator())
        {
            c.extend
        } else {
            0.
        };
    let mut pending = Vec::new();
    if skill == S1 {
        if let Some(j) = nearby
            .into_iter()
            .filter(|&j| b.actors()[j].hp() > 0.)
            .min_by(|&j, &k| {
                let (j, k) = (&b.actors()[j], &b.actors()[k]);
                j.hp_ratio()
                    .total_cmp(&k.hp_ratio())
                    .then(k.deployment().cmp(&j.deployment()))
            })
        {
            let t = &b.actors()[j];
            pending.push((Kind::Guard(t.tile(), 0), t.x, t.y, 0.));
        }
    } else if skill == S2 {
        let targets = b.current_range_targets(i, true, false, None, 0);
        let position = targets
            .iter()
            .find(|&&j| !b.actors()[j].is_flying())
            .or(targets.first())
            .copied()
            .or_else(|| b.ally_targets_in_keys(i, a.range_keys()).first().copied())
            .map(|j| b.actors()[j].position())
            .or_else(|| {
                let (r, col) = a.tile();
                b.range_tiles_of(i)
                    .filter(|&t| b.battlefield().inside(t))
                    .filter_map(|(tr, tc)| {
                        let (lateral, forward) = match a.dir.as_str() {
                            "LEFT" => (tr - r, col - tc),
                            "UP" => (tc - col, tr - r),
                            "DOWN" => (tc - col, r - tr),
                            _ => (tr - r, tc - col),
                        };
                        (lateral == 0 && forward > 0).then_some((forward, tc, tr))
                    })
                    .max()
                    .map(|(_, x, y)| (f64::from(x), f64::from(y)))
            });
        if let Some((x, y)) = position {
            let (dx, dy) = (x - a.x, y - a.y);
            let len = hypot(dx, dy);
            let len = if len == 0. { 1. } else { len };
            pending.push((
                Kind::Tide(dx / len * c.speed, dy / len * c.speed, 0),
                x,
                y,
                0.,
            ));
        }
    } else if skill == S3 {
        let seat = a.field_seat();
        let mut anchors: Vec<_> = b
            .deployment_members(false)
            .filter(|(_, a)| a.field_seat() == seat && a.hp() > 0.)
            .map(|(j, _)| j)
            .collect();
        anchors.sort_by(|&j, &k| {
            let (j, k) = (&b.actors()[j], &b.actors()[k]);
            j.block_capacity()
                .total_cmp(&k.block_capacity())
                .then_with(|| hypot(j.x - a.x, j.y - a.y).total_cmp(&hypot(k.x - a.x, k.y - a.y)))
        });
        for j in anchors.into_iter().take(c.anchors) {
            let t = &b.actors()[j];
            pending.push((Kind::Sea(j), t.x, t.y, c.interval - IV));
        }
    }
    let state = b.actor_mut(i).content_mut().get_or_default::<Zones>();
    for (mut kind, x, y, acc) in pending {
        if let Kind::Guard(_, seq) | Kind::Tide(_, _, seq) = &mut kind {
            state.seq += 1;
            *seq = state.seq;
        }
        state.zones.push(Zone {
            kind,
            x,
            y,
            acc,
            duration,
            elapsed: 0.,
        });
    }
    if skill == S2 {
        let seq = state.seq;
        tide_damage(b, i, seq);
    }
}

// S2 creates a separate damage effect, which others do not replace, per
// enemy and alchemy unit. In this mode each entry draws its own delay.
// Movement and the friendly aura retain their coarser update interval.
fn tide_damage(b: &mut Battle, i: usize, seq: u32) {
    let mut timers: Vec<(usize, f64)> = Vec::new();
    b.every_owned_effect(i, DT, false, move |b| {
        let a = &b.actors()[i];
        let Some(zone) = a.content().get::<Zones>().and_then(|state| {
            state
                .zones
                .iter()
                .find(|z| matches!(z.kind, Kind::Tide(_, _, id) if id == seq))
        }) else {
            return false;
        };
        let c = a.unit_config::<Thorn>().unwrap();
        let scale = c.arts[0];
        let radius = c.radius + c.growth * zone.elapsed;
        let inside: Vec<_> = tide_foes(b, zone.x, zone.y, radius)
            .filter(|&j| !b.actors()[j].is_flying())
            .collect();
        let now = b.time();
        timers.retain(|(j, _)| inside.contains(j));
        for j in inside {
            if !timers.iter().any(|&(target, _)| target == j) {
                timers.push((j, now + b.rng_draw()));
            }
        }
        for (j, next) in &mut timers {
            if now + 1e-9 >= *next && b.actors()[*j].alive {
                *next += 1.;
                damage(b, i, *j, scale, "alchemy");
            }
        }
        true
    });
}

fn damage(b: &mut Battle, i: usize, j: usize, scale: f64, tag: &'static str) {
    let mut d = DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].s.atk * scale);
    d.is_skill = true;
    d.attack_type = AttackType::None;
    d.tags = vec!["skill", tag];
    b.deal_damage(j, d);
}

fn ramp([base, step, cap]: [f64; 3], n: f64) -> f64 {
    let val = base + step * n;
    if cap < base {
        cap.max(val)
    } else {
        cap.min(val)
    }
}

fn tick(b: &mut Battle, i: usize) -> bool {
    let mut state = std::mem::take(b.actor_mut(i).content_mut().get_or_default::<Zones>());
    zone_pulse(b, i, &mut state);
    b.actor_mut(i).content_mut().insert(state);
    true
}

fn zone_pulse(b: &mut Battle, i: usize, state: &mut Zones) {
    if state.zones.is_empty() {
        return;
    }
    let c = b.actors()[i].unit_config::<Thorn>().unwrap().clone();
    let [r0, r1, c0, c1] = b.battlefield().rect.map(f64::from);
    let mut debuffs: Vec<(usize, f64)> = vec![];
    let mut burns = vec![];
    for z in &mut state.zones {
        z.elapsed += IV;
        z.acc += IV;
        match z.kind {
            Kind::Guard((r, col), seq) => {
                let targets: Vec<_> = allies(b, i)
                    .filter(|&j| {
                        let (tr, tc) = b.actors()[j].tile();
                        (tr - r).abs() <= 1 && (tc - col).abs() <= 1
                    })
                    .collect();
                for &j in &targets {
                    apply(
                        b,
                        j,
                        &format!("thorn2:bastion:{}:{}", i + 1, seq),
                        HOLD,
                        json!({"defFlat":c.def}),
                        None,
                    );
                }
                if z.acc >= 1. - 1e-9 {
                    z.acc -= 1.;
                    let regen = b.actors()[i].s.atk * c.regen;
                    if regen > 0. {
                        for &j in &targets {
                            apply(
                                b,
                                j,
                                &format!("thorn2:guard:{}:{}", i + 1, seq),
                                1. + 2. * DT,
                                json!({"hpRegen":regen}),
                                Some(i),
                            );
                        }
                    }
                }
            }
            Kind::Tide(dx, dy, seq) => {
                z.x = (z.x + dx * IV).clamp(c0, c1);
                z.y = (z.y + dy * IV).clamp(r0, r1);
                let r = c.radius + c.growth * z.elapsed;
                let targets: Vec<_> = tide_foes(b, z.x, z.y, r)
                    .filter(|&j| !b.actors()[j].is_flying())
                    .collect();
                // Every alchemy unit holds its own instance on an enemy, so overlapping units multiply.
                for &j in &targets {
                    apply(
                        b,
                        j,
                        &format!("thorn2:rot:{}:{}", i + 1, seq),
                        HOLD,
                        json!({"healingTakenMul":c.heal_taken,"hpRegenMul":c.regen_taken}),
                        None,
                    );
                }
                if z.acc >= 1. - 1e-9 {
                    z.acc -= 1.;
                    for j in b.ally_targets_in_radius(i, (z.x, z.y), r) {
                        damage(b, i, j, c.arts[0], "alchemy");
                    }
                    let regen = b.actors()[i].s.atk * c.regen;
                    if regen > 0. {
                        let targets: Vec<_> = allies(b, i)
                            .filter(|&j| {
                                let t = &b.actors()[j];
                                let (x, y) = (t.x - z.x, t.y - z.y);
                                x * x + y * y <= r * r + 1e-9
                            })
                            .collect();
                        for j in targets {
                            apply(
                                b,
                                j,
                                &format!("thorn2:{}:{}:regen", i + 1, seq),
                                1. + 2. * DT,
                                json!({"hpRegen":regen}),
                                Some(i),
                            );
                        }
                    }
                }
            }
            Kind::Sea(anchor) => {
                let a = &b.actors()[anchor];
                if a.alive {
                    (z.x, z.y) = a.position();
                }
                let n = c.steps.min(((z.elapsed - IV + 1e-9) / c.interval).floor());
                // S3 uses its own polygon range, not the growing circle of S2.
                let targets: Vec<_> = b.actors().iter().enumerate()
                    .filter(|(_, a)| a.is_area_target() && !a.stealthed() && a.body_near(z.x, z.y, 1.5))
                    .map(|(j, _)| j)
                    .collect();
                for &j in &targets {
                    if let Some((_, old)) = debuffs.iter_mut().find(|(id, _)| *id == j) {
                        *old = old.max(n);
                    } else {
                        debuffs.push((j, n));
                    }
                }
                if z.acc >= c.interval - 1e-9 {
                    z.acc -= c.interval;
                    burns.push((targets, ramp(c.arts, n)));
                }
            }
        }
    }
    for (j, n) in debuffs {
        if b.actors()[j].alive {
            let mods: Map<_, _> = [
                ("atkPct", ramp(c.sea_atk, n)),
                ("defPct", ramp(c.sea_def, n)),
                ("resMul", 1. + ramp(c.sea_res, n)),
            ]
            .into_iter()
            .filter(|(_, v)| *v != 0.)
            .map(|(k, v)| (k.into(), json!(v)))
            .collect();
            apply(b, j, "thorn2:sea", HOLD, Value::Object(mods), None);
        }
    }
    for (targets, scale) in burns {
        for j in targets {
            if b.actors()[j].alive {
                damage(b, i, j, scale, "mySea");
            }
        }
    }
    state.zones.retain(|z| z.elapsed < z.duration - 1e-9);
    if b.actors()[i].alive && !state.zones.is_empty() && c.sp > 0. {
        apply(
            b,
            i,
            "thorn2:module",
            HOLD,
            json!({"spRecoveryFlat":c.sp}),
            None,
        );
    }
}

pub(super) fn install(h: &mut Hooks) {
    // Each skill's zone lands with its projectile when the spell comes, and the target is taken then.
    // S2 falls back to a tile when there is no target.
    h.on_skill_spell.on(0, false, |b, i, k| start(b, i, &k.id));
}

fn install_timers(b: &mut Battle, i: usize) {
    b.every_owned_effect(i, IV, false, move |b| vision(b, i));
    b.every_owned_effect(i, IV, false, move |b| tick(b, i));
}
