use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Attr, Battle, Buff, DamageEvent, Flag, TileCoverage, hooks::Hooks,
};
use simcore_model::grid::Tile;
use std::collections::BTreeMap;

const S1: &str = "skchr_leizi2_1";
const S2: &str = "skchr_leizi2_2";
const S3: &str = "skchr_leizi2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const LIFTOFF: &str = "talent:leizi2:liftoff";
const SKILL_UP: &str = "talent:leizi2:skillUp";
const THUNDER_ATK: &str = "skill:leizi2:thunderAtk";
// (row, column), in launch order: up, right, down, left.
const ADJACENT: [Tile; 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

#[derive(Clone, Copy, Debug)]
struct Leizi {
    strike: f64,
    arm_scale: f64,
    accuse: f64,
    tremble: f64,
    skill_multiplier: f64,
    thunder_atk: f64,
    thunder_cap: usize,
    takeoff: f64,
    current_scale: f64,
    current_chance: f64,
    current_tremble: f64,
}

/// No normal attack before this time.
#[derive(Debug, Default)]
struct LandUntil(f64);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let first = &d["namedTalents"][0]["bb"];
    let second = &d["namedTalents"][1]["bb"];
    let init_ramp = n(&d["moduleTalents"], "init_atk", 0.);
    if init_ramp > 0.
        && let Some(TraitBehavior::Librator { init, .. }) = &mut unit.profile.trait_behavior
    {
        *init = init_ramp;
    }
    skill.attack.can_hit_fly = Some(true);
    skill.attack.enabled = true;
    if skill.id == S1 {
        skill.kind = SkillKind::Duration;
        skill.duration = 0.5;
        skill.attack.no_attack = true;
        skill.attack.can_hit_fly = Some(false);
        skill.range = grid(&d["skill"]["rangeGrid"]).or_else(|| {
            // Range 3-19.
            Some(vec![
                [3, 0],
                [2, 0],
                [1, 0],
                [0, 0],
                [0, 1],
                [0, 2],
                [0, 3],
                [-1, 0],
                [-2, 0],
                [-3, 0],
            ])
        });
    } else if skill.id == S2 {
        skill.range = Some(vec![[0, 0]]); // expanded for each deployment
        skill.attack.attack_scale = Some(n(bb, "attack@atk_scale_s2", 1.));
        skill.max_targets = Some(n(bb, "attack@max_target_s2", 3.).floor().max(1.) as usize);
    } else {
        skill.range = grid(&d["skill"]["rangeGrid"]).or_else(|| {
            // Range 2-1.
            Some(vec![
                [2, 0],
                [1, 0],
                [1, 1],
                [0, 0],
                [0, 1],
                [0, 2],
                [-1, 0],
                [-1, 1],
                [-2, 0],
            ])
        });
        skill.attack.attack_scale = Some(n(bb, "attack@atk_scale_s3", 1.));
        // S3's attack hits a circle of `ability_range_radius`, 1 tile by default.
        skill.attack.splash_radius = Some(n(bb, "attack@ability_range_radius", 1.));
        let interval = n(bb, "base_attack_time", 0.);
        if interval != 0. {
            push_mod(
                &mut skill.mods,
                "batPct",
                bat_mod(interval, unit.stats.bat, false),
            );
        }
    }
    unit.attack_condition = Some(|b, i, check| {
        matches!(check, AttackCheck::Target(_) | AttackCheck::LockedTarget(_))
            || !b.actors()[i]
                .content()
                .get::<LandUntil>()
                .is_some_and(|l| l.0 > b.time() + 1e-9)
    });
    unit.kit_config = Some(std::sync::Arc::new(Leizi {
        strike: n(first, "atk_scale_t", 1.),
        arm_scale: n(bb, "attack@atk_scale_s1", 1.),
        accuse: n(second, "atk_scale_t2", 0.),
        tremble: n(second, "not_combat", 0.),
        skill_multiplier: n(first, "atk_scale[skill_up]", 1.),
        thunder_atk: n(bb, "thunder_atk", 0.),
        thunder_cap: n(bb, "thunder_max_stack_cnt", 25.).floor().max(1.) as usize,
        takeoff: if skill.id == S3 { 25. / 30. } else { 28. / 30. }, // take-off time, in seconds
        current_scale: n(bb, "attack@atk_scale_current", 0.),
        current_chance: n(bb, "prob", 0.),
        current_tremble: n(bb, "not_combat", 0.),
    }));
    Ok(())
}

// Breadth-first over orthogonal low tiles, at most three steps away.
fn flood_grid(b: &Battle, i: usize) -> Range {
    let a = &b.actors()[i];
    let (r, c) = a.tile();
    let mut cells = vec![(r, c)];
    let mut start = 0;
    for _ in 0..3 {
        let end = cells.len();
        for index in start..end {
            let (row, col) = cells[index];
            for (dr, dc) in ADJACENT {
                let tile = (row + dr, col + dc);
                if !cells.contains(&tile)
                    && b.battlefield().inside(tile)
                    && b.battlefield().terrain_low(tile)
                {
                    cells.push(tile);
                }
            }
        }
        start = end;
    }
    cells
        .into_iter()
        .map(|(row, col)| {
            let (dr, dc) = (row - r, col - c);
            match a.dir.as_str() {
                "UP" => [-dc, dr],
                "DOWN" => [dc, -dr],
                "LEFT" => [-dr, -dc],
                _ => [dr, dc],
            }
        })
        .collect()
}

fn lift(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    if a.alive && !a.hidden && !a.active {
        let mut buff = Buff::new(LIFTOFF, Value::Null);
        buff.flags = json!({"liftoff": true});
        b.actor_mut(i).put(buff);
    }
}

fn cast(b: &mut Battle, i: usize, tile: Tile, c: Leizi, accuse: bool) {
    let a = &b.actors()[i];
    let seq = a.deployment();
    if a.active && c.thunder_atk > 0. && a.skill_definition().is_some_and(|k| k.id == S2) {
        let at = a
            .buffs()
            .iter()
            .find(|buff| buff.key == THUNDER_ATK)
            .map_or(0, |f| f.stacks);
        let mut buff = Buff::new(THUNDER_ATK, json!({"atkPct": c.thunder_atk}));
        buff.stacks = (at + 1).min(c.thunder_cap);
        b.actor_mut(i).put(buff);
    }
    // The strike lands 0.15 s later, only if she is still in the same deployment.
    b.after_effect(0.15, false, move |b| {
        let a = &b.actors()[i];
        if !a.alive || a.hidden || a.deployment() != seq {
            return;
        }
        let scale = if accuse { c.accuse } else { c.strike };
        let tag = if accuse {
            "leizi2:accuse"
        } else {
            "leizi2:thunder"
        };
        for j in b.enemies_on_tiles(&[tile], TileCoverage::Occupied, true) {
            let a = &b.actors()[i];
            if !b.actors()[j].alive || b.actors()[j].flag(Flag::Sleep) {
                continue;
            }
            let mut hit = DamageEvent::classified(
                Some(i),
                DamageType::Arts,
                a.attack() * scale * a.mul(Attr::AtkScaleMul),
                DamagePath::NotApplicable,
                AttackType::Normal,
            );
            hit.tags = vec!["talent", tag];
            b.deal_damage(j, hit);
            if accuse {
                b.status(i, j, Status::Tremble, c.tremble);
            }
        }
    });
}

#[derive(Debug)]
struct Current {
    point: (f64, f64),
    direction: Tile,
    life: f64,
    deployment: u32,
    last_hits: BTreeMap<usize, f64>,
}

#[derive(Debug, Default)]
struct Currents(Vec<Current>);

fn launch_currents(b: &mut Battle, i: usize, point: (f64, f64)) {
    // 0.28 s after each.
    let gap = b.frame().wait(0.28);
    let deployment = b.actors()[i].deployment();
    for (index, direction) in (0..).zip(ADJACENT) {
        let spawn = move |b: &mut Battle| {
            let a = &b.actors()[i];
            if a.alive && !a.hidden && a.deployment() == deployment {
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Currents>()
                    .0
                    .push(Current {
                        point,
                        direction,
                        life: 3.1,
                        deployment,
                        last_hits: BTreeMap::new(),
                    });
            }
        };
        b.after_effect(f64::from(1 + gap * index) * b.dt(), false, spawn);
    }
}

/// A current hits the same enemy again after 0.6 s, on the frame after.
fn can_hit_again(now: f64, last: f64, dt: f64) -> bool {
    now - last >= 0.6 + dt - 1e-9
}

fn tick_currents(b: &mut Battle, i: usize, c: Leizi) {
    let dt = b.dt();
    let Some(currents) = b.actor_mut(i).content_mut().get_mut::<Currents>() else {
        return;
    };
    let mut currents = std::mem::take(&mut currents.0);
    let tile_at = |(x, y): (f64, f64)| ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32);
    currents.retain_mut(|current| {
        let a = &b.actors()[i];
        current.life -= dt;
        if current.life <= 1e-9 || !a.alive || a.hidden || a.deployment() != current.deployment {
            return false;
        }
        let (x, y) = current.point;
        let (dr, dc) = current.direction;
        let next = (x + f64::from(dc) * dt, y + f64::from(dr) * dt);
        let tile = tile_at(next);
        if tile != tile_at(current.point)
            && (!b.battlefield().inside(tile)
                || b.battlefield().terrain_high(tile)
                || b.ally_indices().any(|k| {
                    let other = &b.actors()[k];
                    other.tile() == tile && other.alive && !other.hidden
                        && other.unit_config::<Leizi>().is_some() && !other.flag(Flag::Liftoff)
                }))
        {
            current.direction = (-dr, -dc);
        } else {
            current.point = next;
        }
        let active = b.actors()[i].active;
        for j in b.enemies_on_tiles(&[tile_at(current.point)], TileCoverage::Occupied, false) {
            let now = b.time();
            if !b.actors()[j].alive
                || b.actors()[j].flag(Flag::Sleep)
                || current
                    .last_hits
                    .get(&j)
                    .is_some_and(|&last| !can_hit_again(now, last, dt))
            {
                continue;
            }
            // The re-hit interval is tracked per enemy and only within this current.
            current.last_hits.insert(j, now);
            let a = &b.actors()[i];
            let mut hit = DamageEvent::classified(
                Some(i),
                DamageType::Arts,
                a.attack() * c.current_scale * a.mul(Attr::AtkScaleMul),
                DamagePath::NotApplicable,
                AttackType::Normal,
            );
            hit.is_skill = true;
            hit.tags = vec!["skill", "leizi2:current"];
            let dealt = b.deal_damage(j, hit);
            if active
                && dealt > 0.
                && b.actors()[j].alive
                && c.current_tremble > 0.
                && b.rng_draw() < c.current_chance
            {
                b.status(i, j, Status::Tremble, c.current_tremble);
            }
        }
        true
    });
    b.actor_mut(i).content_mut().get_or_default::<Currents>().0 = currents;
}

#[derive(Debug)]
struct SavedCharge(f64);

fn strike_arms(b: &mut Battle, i: usize, scale: f64) {
    let seq = b.actors()[i].deployment();
    // S1 strikes 0.3 s in, along three arms; each arm can hit the origin tile.
    b.after_effect(0.3, false, move |b| {
        let a = &b.actors()[i];
        if !a.alive || a.hidden || a.deployment() != seq {
            return;
        }
        for (dr, dc) in [(0, 1), (1, 0), (-1, 0)] {
            let arm = [[0, 0], [dr, dc], [2 * dr, 2 * dc], [3 * dr, 3 * dc]];
            for target in b.grid_targets_unsorted(i, &arm, true) {
                let a = &b.actors()[i];
                let mut damage = DamageEvent::classified(
                    Some(i),
                    DamageType::Phys,
                    a.attack() * scale * a.mul(Attr::AtkScaleMul),
                    DamagePath::Melee,
                    AttackType::Normal,
                );
                damage.is_skill = true;
                damage.tags = vec!["skill", "leizi2:s1"];
                b.deal_damage(target, damage);
            }
        }
    });
}

fn deploy(b: &mut Battle, i: usize, _: bool) {
    if b.hook_owner() != Some(i) {
        return;
    }
    let Some(c) = b.actors()[i].unit_config::<Leizi>().copied() else {
        return;
    };
    lift(b, i);
    if b.actors()[i].is_move_deployment() {
        return;
    }
    let seq = b.actors()[i].deployment();
    let mut counts = BTreeMap::new();
    b.schedule_periodic(Cadence::delayed(31. / 30.), Some(i), move |b| {
        let a = &b.actors()[i];
        if !a.alive || a.hidden || a.deployment() != seq {
            return false;
        }
        if !a.flag(Flag::Stun) {
            let tiles: Vec<_> = b
                .range_tiles_of(i)
                .filter(|&p| b.battlefield().inside(p))
                .collect();
            for tile in tiles {
                if let Some(count) = counts.get_mut(&tile) {
                    *count += 1;
                    if *count >= 15 {
                        *count = 3 + (b.rng_draw() * 5.) as u32;
                        cast(b, i, tile, c, false);
                    }
                } else {
                    counts.insert(tile, (b.rng_draw() * 15.) as u32);
                }
            }
        }
        true
    });
}

// 明断 at skill start: land, and multiply attack for the skill's time.
fn land(b: &mut Battle, i: usize, skill: &SkillContent) {
    if b.hook_owner() != Some(i) {
        return;
    }
    let Some(c) = b.actors()[i].unit_config::<Leizi>().copied() else {
        return;
    };
    // No normal attack during the 0.5 s landing of S2 and S3.
    let landing = if skill.id == S1 { 0. } else { 0.5 };
    let until = b.time() + landing;
    let a = b.actor_mut(i);
    a.remove(LIFTOFF);
    a.content_mut().insert(LandUntil(until));
    let seq = a.deployment();
    if landing > 0. {
        let mode = if skill.id == S2 { 4 } else { 7 };
        b.after_effect(landing, false, move |b| {
            let a = &b.actors()[i];
            if a.alive && a.active && a.deployment() == seq {
                b.switch_attack_mode(i, mode);
            }
        });
    }
    let a = b.actor_mut(i);
    if c.skill_multiplier != 1. {
        a.put(Buff::new(
            SKILL_UP,
            json!({"atkScaleMul": c.skill_multiplier}),
        ));
    }
}

// 明断 at skill end (priority 0, after the trait's reset): take off again once the clip is over.
fn take_off(b: &mut Battle, i: usize, emits: bool) {
    if !emits || b.hook_owner() != Some(i) {
        return;
    }
    let Some(c) = b.actors()[i].unit_config::<Leizi>().copied() else {
        return;
    };
    let a = b.actor_mut(i);
    a.remove(SKILL_UP);
    a.content_mut().insert(LandUntil(0.));
    if a.alive {
        let seq = a.deployment();
        b.after_effect(c.takeoff, false, move |b| {
            if b.actors()[i].deployment() == seq {
                lift(b, i);
                b.switch_attack_mode(i, 0);
            }
        });
    }
}

// 追责 at skill start (priority 0): the low tiles of her range, ring by ring from her tile.
fn accuse(b: &mut Battle, i: usize, skill: &SkillContent) {
    if b.hook_owner() != Some(i) {
        return;
    }
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Leizi>().copied() else {
        return;
    };
    let gap = if skill.id == S1 { 0.07 } else { 0.25 };
    let (r, col) = a.tile();
    let seq = a.deployment();
    let mut rings = BTreeMap::<i32, Vec<Tile>>::new();
    for tile in b
        .range_tiles_of(i)
        .filter(|&p| b.battlefield().inside(p) && b.battlefield().low(p))
    {
        rings
            .entry((tile.0 - r).abs() + (tile.1 - col).abs())
            .or_default()
            .push(tile);
    }
    for (distance, tiles) in rings {
        let fire = move |b: &mut Battle| {
            let a = &b.actors()[i];
            if a.alive && !a.hidden && a.deployment() == seq {
                for tile in tiles {
                    cast(b, i, tile, c, true);
                }
            }
        };
        if distance == 0 {
            fire(b);
        } else {
            b.after_effect(f64::from(distance) * gap, false, fire); // rings spread outward, one per `gap` seconds
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    // Install skill effects after the profession
    // trait so the trait resolves first.
    h.install_unit.on(0, false, |b, i| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Leizi>().copied() else {
            return;
        };
        let id = a.skill_definition().map(|k| k.id.clone());
        let id = id.as_deref();
        let h = b.hooks_mut();
        // Talent 0 (明断).
        h.on_deploy.on_owned(i, 0, false, deploy);
        h.on_skill_start.on_owned(i, 50, false, land);
        h.on_skill_end.on_owned(i, 0, false, take_off);
        // Talent 1 (追责).
        if c.accuse > 0. {
            h.on_skill_start.on_owned(i, 0, false, accuse);
        }
        if id == Some(S1) {
            h.on_skill_open.on_owned(i, 0, false, |b, i, _| {
                if b.hook_owner() == Some(i)
                    && let Some(c) = b.actors()[i].unit_config::<Leizi>().copied()
                {
                    strike_arms(b, i, c.arm_scale);
                }
            });
        }
        if id == Some(S2) {
            h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
                if b.hook_owner() == Some(i) {
                    b.actor_mut(i).remove(THUNDER_ATK);
                }
            });
        }
        if id == Some(S2) {
            b.set_dynamic_skill_grid(i, flood_grid);
        }
        if id == Some(S1) {
            // Keep the ramp across the trait's reset while a charge remains.
            keep_s1_ramp(b, i);
        }
        if id == Some(S3) {
            b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
                let Some(i) = b.hook_owner() else { return };
                if let Some(c) = b.actors()[i].unit_config::<Leizi>().copied() {
                    tick_currents(b, i, c);
                }
            });
        }
    });
    h.on_live_attack_landed.on(0, false, |b, i, point, _| {
        let a = &b.actors()[i];
        if a.active && a.skill_definition().is_some_and(|k| k.id == S3) {
            launch_currents(b, i, point);
        }
    });
}

fn keep_s1_ramp(b: &mut Battle, i: usize) {
    let h = b.hooks_mut();
    h.on_skill_end.on_owned(i, 100, false, |b, i, emits| {
        let a = &b.actors()[i];
        if emits && b.hook_owner() == Some(i) && a.alive && a.charges() > 0 {
            let saved = crate::professions::librator_charge(b, i);
            b.actor_mut(i).content_mut().insert(SavedCharge(saved));
        }
    });
    h.on_skill_end.on_owned(i, -100, false, |b, i, emits| {
        if !emits || b.hook_owner() != Some(i) {
            return;
        }
        if let Some(saved) = b.actor_mut(i).content_mut().get_mut::<SavedCharge>() {
            let charge = std::mem::take(&mut saved.0);
            if charge > 0. {
                crate::professions::set_librator_charge(b, i, charge);
            }
        }
    });
}

#[test]
fn a_stationary_target_can_take_five_hits_per_current() {
    let dt = simcore_engine::engine::Frame::FIELD.seconds;
    let mut hits = vec![0];
    for frame in 1..93 {
        if can_hit_again(frame as f64 * dt, *hits.last().unwrap() as f64 * dt, dt) {
            hits.push(frame);
        }
    }
    assert_eq!(hits, [0, 19, 38, 57, 76]);
}
