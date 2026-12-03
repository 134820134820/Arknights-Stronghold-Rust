use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DT, DamageEvent, Flag, SpGainOptions, SpSource, StatusEvent, hooks::Hooks,
};
use std::rc::Rc;

const S1: &str = "skchr_heyak_1";
const S2: &str = "skchr_heyak_2";
const S3: &str = "skchr_heyak_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const WEIGHTLESS: &str = "heyak:weightless";
const AWAY: &str = "heyak:away";
const FRAGILE_EVERY: f64 = 0.2;

#[derive(Clone, Copy, Debug)]
struct Hooleyak {
    lift: f64,
    lift_chance: f64,
    shots: usize,
    anti_air: f64,
    silence: f64,
    weightless_above: f64,
    fragile_below: f64,
    fragile: f64,
    penetration: f64,
    sp: f64,
    wind_min: f64,
    wind_max: f64,
}

#[derive(Debug, Default)]
struct SingleShot(Option<usize>);

#[derive(Debug, Default)]
struct Winds(Vec<Wind>);

#[derive(Debug)]
struct Wind {
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
    left: f64,
    age: f64,
    owner: usize,
    deployment: u32,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = if d["loadout"]["moduleId"] == "uniequip_004_heyak" {
        &Value::Null
    } else {
        &d["traitBb"]
    };
    let rider = &d["moduleTalents"];
    let penetration = n(tb, "magic_resist_penetrate_fixed", 0.);
    if penetration > 0. {
        unit.talents.push(Talent::Permanent {
            key: "trait:heyak:resIgnore".into(),
            mods: vec![("resIgnoreFlat".into(), penetration)],
        });
    }
    match k.id.as_str() {
        S1 => {
            k.kind = instant_kind(k.charges);
            k.max_targets = Some(2);
            k.attack.enabled = true;
            k.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        S2 => {
            k.attack.enabled = true;
            k.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
        }
        _ => {
            let bat = n(bb, "base_attack_time", 0.);
            if bat != 0. {
                bat_layered(
                    &d["skill"],
                    &mut k.mods,
                    bat_mod(bat, unit.stats.bat, false),
                );
            }
            k.range = grid(&d["skill"]["rangeGrid"]).or_else(|| {
                Some(
                    [1, 0, -1]
                        .into_iter()
                        .flat_map(|r| (0..=4).map(move |c| [r, c]))
                        .collect(),
                )
            });
            k.attack.no_attack = true;
        }
    }
    let min = n(bb, "attack@min_atk_scale", 0.);
    let shots = string(&d["skill"], "description", "")
        .match_indices("连发")
        .find_map(|(i, _)| {
            let prefix = &string(&d["skill"], "description", "")[..i];
            let start = prefix.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            prefix[start..].parse::<usize>().ok()
        })
        .unwrap_or(9)
        .max(1);
    unit.kit_config = Some(Rc::new(Hooleyak {
        lift: if k.id == S1 {
            n(bb, "levitate", 0.)
        } else {
            n(bb, "attack@levitate", 0.)
        },
        lift_chance: n(bb, "attack@prob", 0.),
        shots,
        anti_air: n(t0, "atk_scale", 1.),
        silence: n(t0, "silence", 0.),
        weightless_above: n(t1, "hp_ratio", 1.),
        fragile_below: n(rider, "hp_ratio", 0.),
        fragile: ((n(rider, "damage_scale", 1.) - 1.) * 1e6).round() / 1e6,
        penetration,
        sp: n(tb, "sp", 0.),
        wind_min: min,
        wind_max: n(bb, "attack@max_atk_scale", min),
    }));
    Ok(())
}

fn same_deployment(b: &Battle, w: &Wind) -> bool {
    let a = &b.actors()[w.owner];
    a.alive && !a.hidden && a.deployment() == w.deployment
}

fn wind_hit(b: &mut Battle, w: &Wind, c: Hooleyak) -> bool {
    let candidates = b.actors().iter().enumerate().filter(|&(j, a)| {
        let (x, y) = a.position();
        let inside = if let Some(shape) = a.enemy_shape() {
            let [x0, x1, y0, y1] = shape.bounds(x, y);
            x0 <= w.x + 0.5 && x1 >= w.x - 0.5 && y0 <= w.y + 0.5 && y1 >= w.y - 0.5
        } else {
            (x - w.x).abs() <= 0.5 + 1e-9 && (y - w.y).abs() <= 0.5 + 1e-9
        };
        inside && b.can_target_with_profile(w.owner, j)
    });
    let target = nearest_by_distance(candidates.map(|(j, a)| (j, a.body_distance(w.x, w.y))));
    let Some(j) = target else { return false };
    let away = !same_deployment(b, w);
    b.status(w.owner, j, Status::Levitate, c.lift);
    if b.actors()[j].alive {
        let scale = c.wind_min + (c.wind_max - c.wind_min) * (w.age / 1.77).min(1.);
        let mut hit = DamageEvent::new(
            Some(w.owner),
            DamageType::Arts,
            b.actors()[w.owner].attack() * scale,
        );
        hit.is_attack = true;
        hit.is_skill = true;
        if away {
            hit.res_ignore_flat = -c.penetration;
            hit.tags = vec![AWAY];
        }
        b.deal_damage(j, hit);
    }
    true
}

fn start_winds(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    if a.attack_cooldown() > 0. || a.hidden || a.flag(Flag::Stun) || a.flag(Flag::Disarm) {
        return;
    }
    let Some(j) = b
        .unsorted_range_targets(i)
        .into_iter()
        .find(|&j| !b.actors()[j].flag(Flag::Sleep))
    else {
        return;
    };
    let (r, col) = a.tile();
    let seq = a.deployment();
    let (dx, dy) = match a.dir.as_str() {
        "UP" => (0., 1.),
        "DOWN" => (0., -1.),
        "LEFT" => (-1., 0.),
        _ => (1., 0.),
    };
    let interval = a.interval();
    b.actor_mut(i).set_attack_timing(interval, None);
    b.record_skill_attack(i);
    for lane in [0., 1., -1.] {
        let wind = Wind {
            x: f64::from(col) - lane * dy,
            y: f64::from(r) + lane * dx,
            dx,
            dy,
            left: 5.,
            age: 0.,
            owner: i,
            deployment: seq,
        };
        let delay = b.rng_draw() * 0.3;
        b.after_effect(delay, false, move |b| {
            if same_deployment(b, &wind)
                && let Some(c) = b.actors()[i].unit_config::<Hooleyak>().copied()
                && !wind_hit(b, &wind, c)
            {
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Winds>()
                    .0
                    .push(wind);
            }
        });
    }
    b.emit_skill_attack(i, &[j]);
}

fn fly_winds(b: &mut Battle, i: usize, c: Hooleyak) {
    let Some(flights) = b.actor_mut(i).content_mut().get_mut::<Winds>() else {
        return;
    };
    let mut winds = std::mem::take(&mut flights.0);
    for index in (0..winds.len()).rev() {
        let w = &mut winds[index];
        let step = DT.min(w.left);
        w.x += w.dx * step;
        w.y += w.dy * step;
        w.left -= step;
        w.age += DT;
        if wind_hit(b, w, c) || w.left <= 1e-9 {
            winds.remove(index);
        }
    }
    b.actor_mut(i).content_mut().get_or_default::<Winds>().0 = winds;
}

fn update_weightless(b: &mut Battle, i: usize, c: Hooleyak) {
    let a = &b.actors()[i];
    let in_range = if a.alive && !a.hidden {
        b.range_targets_in_index_order(i, false)
    } else {
        vec![]
    };
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        if !a.is_enemy() || !a.alive {
            continue;
        }
        let mine = a.buffs().iter().find(|buff| buff.key == WEIGHTLESS);
        let wants = in_range.contains(&j)
            && !a.flag(Flag::Sleep)
            && a.hp_ratio() > c.weightless_above + 1e-9
            && !a
                .buffs()
                .iter()
                .any(|buff| buff.key != WEIGHTLESS && buff.key.ends_with(":weightless"));
        if wants && mine.is_none() {
            let mut buff = Buff::new(WEIGHTLESS, json!({"massFlat": -1}));
            buff.source = Some(i);
            b.actor_mut(j).put(buff);
        } else if !wants && mine.is_some_and(|buff| buff.source == Some(i)) {
            b.actor_mut(j).remove(WEIGHTLESS);
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Hooleyak>().copied() else {
            return;
        };
        b.hooks_mut()
            .on_damage_hit
            .on_owned(i, 0, false, |b, j, hit| {
                let i = b.hook_owner().unwrap();
                if hit.source == Some(i)
                    && hit.is_attack
                    && !hit.tags.contains(&AWAY)
                    && b.actors()[j].is_enemy()
                    && b.actors()[j].is_flying()
                {
                    let c = *b.actors()[i].unit_config::<Hooleyak>().unwrap();
                    hit.amount *= c.anti_air;
                    b.status(i, j, Status::Silence, c.silence);
                }
            });
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            let Some(i) = b.hook_owner() else { return };
            let Some(c) = b.actors()[i].unit_config::<Hooleyak>().copied() else {
                return;
            };
            update_weightless(b, i, c);
        });
        if c.fragile > 0. {
            b.every_owned_effect(i, FRAGILE_EVERY, true, move |b| {
                if b.actors()[i].alive && !b.actors()[i].hidden {
                    for j in b.range_targets_in_index_order(i, false) {
                        if !b.actors()[j].flag(Flag::Sleep)
                            && b.actors()[j].hp_ratio() < c.fragile_below - 1e-9
                        {
                            let mut event =
                                StatusEvent::new(Status::ArtsFragile, FRAGILE_EVERY + 0.1);
                            event.value = Some(c.fragile);
                            b.apply_status(Some(i), j, event);
                        }
                    }
                }
                true
            });
        }
        if b.actors()[i]
            .skill_definition()
            .is_some_and(|skill| skill.id == S2)
        {
            b.hooks_mut()
                // target choice: S2 MultiRangedAttack selects before every spell (_selectTargetTiming 1), so it runs with the engine's selection.
                .on_select_attack_targets
                .on_owned(i, 0, false, |b, i, targets| {
                    if b.hook_owner() != Some(i) {
                        return;
                    }
                    let a = &b.actors()[i];
                    let Some(c) = a
                        .unit_config::<Hooleyak>()
                        .filter(|_| a.active && a.skill_definition().is_some_and(|k| k.id == S2))
                    else {
                        return;
                    };
                    let shots = c.shots;
                    let mut candidates = b.unsorted_range_targets(i);
                    for &j in a.blocked_enemies() {
                        if b.can_target_with_profile(i, j) && !candidates.contains(&j) {
                            candidates.push(j);
                        }
                    }
                    candidates.retain(|&j| !b.actors()[j].flag(Flag::Sleep));
                    if targets.is_empty() || candidates.is_empty() {
                        return;
                    }
                    targets.clear();
                    targets
                        .extend((0..shots).map(|_| {
                            candidates[(b.rng_draw() * candidates.len() as f64) as usize]
                        }));
                });
        }
        if b.actors()[i]
            .skill_definition()
            .is_some_and(|skill| skill.id == S3)
        {
            b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
                let Some(i) = b.hook_owner() else { return };
                let Some(c) = b.actors()[i].unit_config::<Hooleyak>().copied() else {
                    return;
                };
                fly_winds(b, i, c);
            });
        }
    });
    h.on_before_attack
        .on(-10, false, |b, i, targets, is_skill, _| {
            if !is_skill || !b.actors()[i].skill_definition().is_some_and(|k| k.id == S1) {
                return;
            }
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<SingleShot>()
                .0 = (targets.len() == 1).then(|| targets[0]);
        });
    h.on_damage_hit.on(10, false, |b, j, hit| {
        let Some(i) = hit
            .source
            .filter(|_| hit.is_attack && hit.is_skill && b.actors()[j].is_enemy())
        else {
            return;
        };
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Hooleyak>().copied() else {
            return;
        };
        let id = a.skill_definition().map(|k| k.id.as_str());
        let lift = match id {
            Some(S1) => {
                let target = &mut b
                    .actor_mut(i)
                    .content_mut()
                    .get_or_default::<SingleShot>()
                    .0;
                *target == Some(j) && target.take().is_some()
            }
            Some(S2) => c.lift_chance > 0. && c.lift > 0. && b.rng_draw() < c.lift_chance,
            _ => false,
        };
        if lift {
            b.status(i, j, Status::Levitate, c.lift);
        }
    });
    h.on_damage_taken.on(0, false, |b, j, hit, _| {
        let Some(i) = hit.source.filter(|_| {
            hit.is_attack
                && hit.attack_type != simcore_engine::engine::AttackType::Splash
                && !hit.tags.contains(&AWAY)
        }) else {
            return;
        };
        if b.actors()[j].elite_or_boss()
            && let Some(c) = b.actors()[i].unit_config::<Hooleyak>()
        {
            b.gain_skill_points(i, c.sp, SpSource::Trait, SpGainOptions::default());
        }
    });
    h.on_skill_tick.on_kit::<Hooleyak>(|b, i, k| {
        if k.id == S3 && b.actors()[i].unit_config::<Hooleyak>().is_some() {
            start_winds(b, i);
        }
    });
}
