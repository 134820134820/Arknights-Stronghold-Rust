use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DamageEvent, Flag, MASS_LOSS, SpGainOptions, SpSource, hooks::Hooks,
};

const S1: &str = "skchr_heyak_1";
const S2: &str = "skchr_heyak_2";
const S3: &str = "skchr_heyak_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const WEIGHTLESS: &str = "heyak:weightless";
const AWAY: &str = "heyak:away";

#[derive(Clone, Copy, Debug)]
struct Hooleyak {
    lift: f64,
    lift_chance: f64,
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
    // This module (ISW-A) has no trait effect in this mode.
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
            k.max_targets = Some(2); // S1 hits two targets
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
                // Default range: three rows, from her own column to 4 tiles ahead.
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
    unit.kit_config = Some(std::sync::Arc::new(Hooleyak {
        lift: if k.id == S1 {
            n(bb, "levitate", 0.)
        } else {
            n(bb, "attack@levitate", 0.)
        },
        lift_chance: n(bb, "attack@prob", 0.),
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
    // The wind catches enemies overlapping a 1 x 1 box around it.
    let candidates = b.actors().iter().enumerate().filter(|&(j, a)| {
        a.overlaps_box(w.x, w.y, 0.5, 0.5) && b.can_target_with_profile(w.owner, j)
    });
    let target = nearest_by_distance(candidates.map(|(j, a)| (j, a.body_distance(w.x, w.y))));
    let Some(j) = target else { return false };
    let away = !same_deployment(b, w);
    b.status(w.owner, j, Status::Levitate, c.lift);
    if b.actors()[j].alive {
        // A wind's damage grows during its first 1.77 s.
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
    // The clip lasts 3.2 s and is stretched to at most 1.2 times that. This runs before the frame's cooldown tick.
    let interval = a.interval();
    let spacing = a.attack_spacing(interval.min(3.2 * 1.2), false);
    let wait = spacing - b.dt();
    b.actor_mut(i).set_attack_timing(wait, None);
    b.record_skill_attack(i);
    // Three winds, one on her own lane and one on each side. Each lasts 5 s.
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
    let dt = b.dt();
    let Some(flights) = b.actor_mut(i).content_mut().get_mut::<Winds>() else {
        return;
    };
    let mut winds = std::mem::take(&mut flights.0);
    // Newer winds are resolved first. They travel one tile per second.
    for index in (0..winds.len()).rev() {
        let w = &mut winds[index];
        let step = dt.min(w.left);
        w.x += w.dx * step;
        w.y += w.dy * step;
        w.left -= step;
        w.age += dt;
        if wind_hit(b, w, c) || w.left <= 1e-9 {
            winds.remove(index);
        }
    }
    b.actor_mut(i).content_mut().get_or_default::<Winds>().0 = winds;
}

/// 失重 on each enemy in range that is awake and above `weightless_above` of its HP; it goes when the enemy
/// stops qualifying. An enemy holds only one 失重, whoever gives it.
fn update_weightless(b: &mut Battle, i: usize, c: Hooleyak) {
    let a = &b.actors()[i];
    let in_range = if a.alive && !a.hidden {
        b.range_targets_in_index_order(i, false)
    } else {
        vec![]
    };
    // Outside the range only one that still holds the state matters.
    let enemies: Vec<_> = b
        .field_foes()
        .filter(|(j, e)| e.buff(WEIGHTLESS).is_some() || in_range.contains(j))
        .map(|(j, _)| j)
        .collect();
    b.lease_aura(
        enemies,
        WEIGHTLESS,
        Some(MASS_LOSS),
        Some(i),
        |b, j| {
            let a = &b.actors()[j];
            in_range.contains(&j) && !a.flag(Flag::Sleep) && a.hp_ratio() > c.weightless_above + 1e-9
        },
        || {
            let mut buff = Buff::new(WEIGHTLESS, json!({"massFlat": -1}));
            buff.source = Some(i);
            buff
        },
    );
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
        b.hooks_mut().on_tick.watch(i, Watch::ANYONE | Watch::HEALTH, |b, _| {
            let Some(i) = b.hook_owner() else { return };
            let Some(c) = b.actors()[i].unit_config::<Hooleyak>().copied() else {
                return;
            };
            update_weightless(b, i, c);
        });
        if c.fragile > 0. {
            b.hold_aura_on(i, Watch::ANYONE | Watch::HEALTH, move |b| {
                let on = b.actors()[i].alive && !b.actors()[i].hidden;
                let mut foes =
                    if on { b.range_targets_in_index_order(i, false) } else { Vec::new() };
                foes.retain(|&j| {
                    let e = &b.actors()[j];
                    !e.flag(Flag::Sleep) && e.hp_ratio() < c.fragile_below - 1e-9
                });
                b.lease_status_on(&foes, Status::ArtsFragile, i, c.fragile);
            });
        }
        if b.actors()[i]
            .skill_definition()
            .is_some_and(|skill| skill.id == S2)
        {
            b.hooks_mut()
                // Select S2 targets anew for each strike.
                .on_select_attack_targets
                .on_owned(i, 0, false, |b, i, targets| {
                    if b.hook_owner() != Some(i) {
                        return;
                    }
                    let a = &b.actors()[i];
                    if !a.active || !a.skill_definition().is_some_and(|k| k.id == S2) {
                        return;
                    }
                    let mut candidates = b.unsorted_range_targets(i);
                    for &j in a.blocked_enemies() {
                        if b.can_target_with_profile(i, j) && !candidates.contains(&j) {
                            candidates.push(j);
                        }
                    }
                    candidates.retain(|&j| !b.actors()[j].flag(Flag::Sleep));
                    targets.clear();
                    if !candidates.is_empty() {
                        targets.push(candidates[(b.rng_draw() * candidates.len() as f64) as usize]);
                    }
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
        .on(-10, false, |b, i, targets, is_skill, profile| {
            if is_skill && b.actors()[i].skill_definition().is_some_and(|k| k.id == S2) {
                // S2 fires nine shots, each with its own target.
                profile.spell_targets = true;
            }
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
        // The lift comes first, so the anti-air talent sees the lifted target.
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
                && !hit.off_target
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
