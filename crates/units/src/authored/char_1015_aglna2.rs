// The operator's kit, her glide and her marker summon.
use super::*;
use serde_json::json;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent, DeathReason, Flag, MASS_LOSS, Grant};
use simcore_engine::engine::{EnemyTiles, TileCoverage};
use std::collections::BTreeSet;

pub(super) const SKILLS: &[&str] = &["skchr_aglna2_1", "skchr_aglna2_2", "skchr_aglna2_3"];
const MARKER: &str = "token_10071_aglna2_agairp";
const CHANT: &str = "aglna2:chant";
const MOVE: &str = "aglna2:move";
const EXTRA: &str = "aglna2:extra";
const CLIP: &str = "aglna2:clip";
/// S1 and S3 open with a take-off that takes the place of an attack: a 1.0 s clip, not scaled by
/// attack speed. When it ends she switches to the attack mode, whose attack is ready at once.
/// Every skill ends in a landing clip of 1.0 s, which hands over to the fresh default attack.
const CLIP_TIME: f64 = 1.0;
// A default grid and seconds between movement checks.
const X4: &[[i32; 2]] = &[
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
const MOVE_CHECK: f64 = 0.1;

#[derive(Debug, Clone)]
struct Angelina {
    mode: usize,
    range: Range,
    hi: f64,
    lo: f64,
    light: f64,
    dance_atk: f64,
    dance_heal: f64,
    levitate: f64,
    groundbind: f64,
    air_guard: f64,
    air_slow: f64,
    ground_limit: usize,
    max_targets: usize,
    block_aspd: f64,
    free_aspd: f64,
}

/// A take-off or landing clip pending until its attack is allowed to start.
#[derive(Debug, Default)]
struct Clip(bool);

#[derive(Debug, Default)]
struct Flight {
    origin: Option<((i32, i32), String)>,
    marker: Option<usize>,
    moving: bool,
    activation: u32,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let mode = skill_index(SKILLS, &s.id).ok_or("Angelina skill")?;
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let range = grid(&d["skill"]["rangeGrid"]).unwrap_or_default();
    let max_targets = n(bb, "attack@max_target", 1.).floor().max(1.) as usize;
    u.profile.trait_behavior = None; // The default skywalker air block holds only in skill modes here.
    s.range = Some(range.clone());
    s.max_targets = Some(max_targets);
    push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
    match mode {
        0 => {
            s.kind = SkillKind::Duration;
            s.activate_on_deploy = true;
            s.sp_type = SpType::None;
            s.cost = 0.;
            s.rule = SkillTrigger::Never;
        }
        1 => {
            s.attack.enabled = true;
            s.attack.damage = Some(DamageType::Arts);
            push_mod(
                &mut s.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
        }
        _ => {
            let mut expanded = range.clone();
            expanded.extend(X4.iter().filter(|p| !range.contains(p)).copied());
            s.range = Some(expanded.clone());
            // Use the configured skill trigger grid when available, otherwise use the owner's active range.
            if s.rule != SkillTrigger::Official {
                s.trigger_range = Some(expanded);
                s.rule = SkillTrigger::ActiveRange;
            }
            s.kind = SkillKind::Ammo;
            s.ammo = n(bb, "attack@trigger_time", 1.).floor().max(1.) as usize;
            s.attack.enabled = true;
            s.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
        }
    }
    u.kit_config = Some(std::sync::Arc::new(Angelina {
        mode,
        range,
        max_targets,
        hi: n(t0, "atk_scale_hi", 0.),
        lo: n(t0, "atk_scale_lo", 0.),
        light: n(t0, "mass_level", 3.),
        dance_atk: n(t1, "atk", 0.),
        dance_heal: n(t1, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        levitate: n(bb, "buff_duration_levitate", 0.),
        groundbind: n(bb, "buff_duration_ground_bound", 0.),
        air_guard: n(bb, "damage_resistance", 0.),
        air_slow: -n(bb, "move_speed", 0.),
        ground_limit: n(bb, "attack@max_walk_target", max_targets as f64)
            .floor()
            .max(0.) as usize,
        block_aspd: n(bb, "aglna2_s_3[blocked].attack_speed", 0.),
        free_aspd: n(bb, "aglna2_s_3[unblocked].attack_speed", 0.),
    }));
    Ok(())
}

fn glide(b: &mut Battle, unit: usize, levitate: f64, groundbind: f64) {
    let dt = b.dt();
    // The sweep advances at 6 tiles per second for 4 tiles, with a 3 × 1.3 head.
    let a = &b.actors()[unit];
    let (r, c) = a.tile();
    let (fr, fc) = a.front_tile();
    let (dx, dy) = (f64::from(fc - c), f64::from(fr - r));
    let (x, y) = a.position();
    let start = b.time();
    let mut hit = BTreeSet::new();
    let mut sweep = move |b: &mut Battle| {
        let lead = ((b.time() - start) * 6.).min(4.);
        for target in 0..b.actors().len() {
            let e = &b.actors()[target];
            if !e.is_enemy()
                || !e.alive
                || e.hidden
                || e.flag(Flag::Untargetable)
                || e.flag(Flag::Sleep)
                || e.stealthed()
                || hit.contains(&target)
            {
                continue;
            }
            let (ex, ey) = (e.x - x, e.y - y);
            let along = ex * dx + ey * dy;
            let side = (ex * dy - ey * dx).abs();
            if side <= 1.5 + 1e-9 && along >= -0.65 - 1e-9 && along <= lead + 0.65 + 1e-9 {
                hit.insert(target);
                let (status, duration) = if e.is_flying() {
                    (Status::Groundbind, groundbind)
                } else {
                    (Status::Levitate, levitate)
                };
                b.status(unit, target, status, duration);
            }
        }
        lead < 4.
    };
    if sweep(b) {
        b.every_effect(dt, false, sweep);
    }
}

/// The take-off and landing clips need no target and can play on an empty lane. The following mode starts with a
/// fresh attack (cooldown cleared); a stun ends the clip and hands over at once.
fn play_clip(b: &mut Battle, unit: usize) {
    let a = b.actor_mut(unit);
    if a.flag(Flag::Stun) {
        a.remove(CLIP);
        return;
    }
    if !a.alive || !a.content().get::<Clip>().is_some_and(|t| t.0) || a.flag(Flag::Disarm) {
        return;
    }
    a.content_mut().get_or_default::<Clip>().0 = false;
    a.reset_attack_cooldown();
    let mut f = Buff::new(CLIP, Value::Null);
    f.left = CLIP_TIME;
    // She stays in the air, and blocks as a flier, until she has landed.
    f.flags = json!({"disarm":true,"liftoff":true,"blockFly":true});
    a.put(f);
}

fn extra_damage(b: &mut Battle, target: usize, hit: &DamageEvent) {
    let Some(unit) = hit.source else { return };
    let a = &b.actors()[unit];
    let e = &b.actors()[target];
    let Some(c) = a.unit_config::<Angelina>() else {
        return;
    };
    if !a.alive
        || a.hidden
        || !e.is_enemy()
        || !e.alive
        || e.hp() <= 0.
        // Ordinary damage triggers the bonus, including
        // splash and periodic damage. Additional hits
        // cannot trigger another bonus hit. Elemental
        // buildup and direct HP loss do not qualify.
        || hit.kind == DamageType::Element
        || hit.attack_type == AttackType::Addition
        || hit.tags.iter().any(|tag| matches!(*tag, EXTRA | "addition"))
    {
        return;
    }
    let scale = if e.mass() <= c.light { c.hi } else { c.lo };
    if scale > 0. {
        // This hit deals additional Arts damage.
        let mut rider = DamageEvent::new(Some(unit), DamageType::Arts, a.attack() * scale);
        rider.attack_type = AttackType::Addition;
        rider.tags.extend(["talent", EXTRA, "addition"]);
        b.deal_damage(target, rider);
    }
}

/// 失重 on each enemy in range while she is aloft, gone when the enemy leaves. An enemy has a single
/// 失重 state whoever gives it (aura.rs MASS_LOSS).
fn tick_weightless(b: &mut Battle, unit: usize) {
    let a = &b.actors()[unit];
    let key = format!("aglna2:weightless:{}", unit + 1);
    let in_range = if a.alive && !a.hidden && a.flag(Flag::Liftoff) {
        b.range_targets_in_index_order(unit, false)
    } else {
        Vec::new()
    };
    // Includes enemies knocked out this tick: they keep the 失重 they held.
    let enemies: Vec<usize> = (0..b.actors().len())
        .filter(|&j| b.in_enemy_list(j))
        .collect();
    b.lease_aura(
        enemies,
        &key,
        Some(MASS_LOSS),
        None,
        |_, j| in_range.contains(&j),
        || {
            let mut buff = Buff::new(&key, json!({"massFlat":-1}));
            buff.source = Some(unit);
            buff
        },
    );
}

fn dance(b: &mut Battle, unit: usize, atk: f64, regen: f64) {
    let source = &b.actors()[unit];
    let aloft: Vec<_> = if source.alive && !source.hidden {
        allies_for(b, unit)
            .into_iter()
            .filter(|&i| b.actors()[i].is_operator() && b.actors()[i].flag(Flag::Liftoff))
            .collect()
    } else {
        Vec::new()
    };
    if atk > 0. {
        b.lease_on(&aloft, "talent:aglna2:dance", unit, atk, || json!({"atkPct":atk}));
    }
    if regen > 0. {
        let blocking: Vec<_> =
            aloft.into_iter().filter(|&i| b.actors()[i].is_blocking()).collect();
        b.lease_on(&blocking, "talent:aglna2:dance:regen", unit, regen, || {
            json!({"hpRegenRatio":regen})
        });
    }
}

fn anchored_grid(b: &Battle, unit: usize) -> Range {
    let a = &b.actors()[unit];
    if a.content()
        .get::<Flight>()
        .and_then(|f| f.origin.as_ref())
        .is_some_and(|(tile, _)| *tile != a.tile())
    {
        return X4.to_vec();
    }
    a.skill_definition()
        .and_then(|s| s.range.clone())
        .unwrap_or_default()
}

fn original_keys(b: &Battle, unit: usize) -> Vec<u16> {
    let a = &b.actors()[unit];
    let (Some(c), Some((tile, facing))) = (
        a.unit_config::<Angelina>(),
        a.content().get::<Flight>().and_then(|f| f.origin.as_ref()),
    ) else {
        return Vec::new();
    };
    b.anchored_range_keys(unit, *tile, facing, &c.range)
}

fn move_target(b: &Battle, unit: usize) -> Option<(i32, i32)> {
    let a = &b.actors()[unit];
    let flight = a.content().get::<Flight>()?;
    let mut targets = b.enemies_on_tiles(
        EnemyTiles::RangeKeys(&original_keys(b, unit)),
        TileCoverage::Collider,
        true,
    );
    b.sort_enemy_targets(unit, &mut targets, None);
    targets.into_iter().find_map(|j| {
        let e = &b.actors()[j];
        let tile = e.tile();
        (e.is_flying()
            && e.blocker.is_none()
            && ![Flag::Unblockable, Flag::Levitate, Flag::Fear, Flag::Attract]
                .into_iter()
                .any(|f| e.flag(f))
            && e.enemy_definition()
                .is_some_and(|enemy| enemy.block_cnt <= a.block_capacity())
            && tile != a.tile()
            && b.battlefield().fly_destination(tile)
            // The tile must hold no downed unit and no living unit other than her marker; a piece waiting to
            // return does not count.
            && !match flight.marker.filter(|&m| b.actors()[m].tile() == tile) {
                Some(m) => b.reserved(tile, Some(m)),
                None => b.occupied_or_down(tile),
            })
        .then_some(tile)
    })
}

fn drop_marker(b: &mut Battle, unit: usize) {
    let marker = b
        .actor_mut(unit)
        .content_mut()
        .get_or_default::<Flight>()
        .marker
        .take();
    if let Some(marker) = marker {
        b.withdraw_token(marker);
    }
}

fn move_to(b: &mut Battle, unit: usize, tile: (i32, i32)) {
    let Some(origin) = b.actors()[unit]
        .content()
        .get::<Flight>()
        .and_then(|f| f.origin.as_ref())
        .map(|(p, _)| *p)
    else {
        return;
    };
    if tile == origin {
        drop_marker(b, unit);
    }
    if !b.move_redeploy(unit, tile, false) {
        return;
    }
    if tile == origin {
        b.set_extra_range(unit, Vec::new());
        return;
    }
    if !b.actors()[unit]
        .content()
        .get::<Flight>()
        .and_then(|f| f.marker)
        .is_some_and(|m| b.actors()[m].alive)
    {
        let marker = b.spawn_kit_token(unit, MARKER, origin, |u, _| {
            u.profile.no_attack = true;
            u.skill = None;
            u.initial_token_flags.before.push(("trait:aglna2:marker",
                json!({"invulnerable":true,"untargetable":true,"isolated":true,"noBlock":true,"noHeal":true})));
        });
        b.actor_mut(unit)
            .content_mut()
            .get_or_default::<Flight>()
            .marker = marker;
    }
    use simcore_engine::engine::stage::COLS;
    let grid = original_keys(b, unit)
        .into_iter()
        .map(|key| {
            let key = i32::from(key);
            (key / COLS, key % COLS)
        })
        .collect();
    b.set_extra_range(unit, grid);
}

fn check_flight(b: &mut Battle, unit: usize) {
    let a = &b.actors()[unit];
    let Some(flight) = a.content().get::<Flight>() else {
        return;
    };
    if !a.alive
        || a.hidden
        || !a.active
        || flight.moving
        || a.is_blocking()
        || a.flag(Flag::Stun)
    {
        return;
    }
    let Some((r, c)) = move_target(b, unit) else {
        return;
    };
    let (ar, ac) = a.tile();
    // She moves at 2 tiles per second.
    let span = simcore_engine::math::hypot(f64::from(r - ar), f64::from(c - ac)) / 2.;
    let activation = flight.activation;
    b.actor_mut(unit)
        .content_mut()
        .get_or_default::<Flight>()
        .moving = true;
    b.release(unit);
    let mut f = Buff::new(MOVE, Value::Null);
    f.left = span + 1.;
    f.flags = json!({"disarm":true,"invulnerable":true,"noHeal":true,"noBlock":true});
    b.actor_mut(unit).put(f);
    b.after_effect(span, false, move |b| {
        b.actor_mut(unit).remove(MOVE);
        let a = &b.actors()[unit];
        if !a.alive
            || a.hidden
            || !a.active
            || !a
                .content()
                .get::<Flight>()
                .is_some_and(|f| f.activation == activation)
        {
            return;
        }
        b.actor_mut(unit)
            .content_mut()
            .get_or_default::<Flight>()
            .moving = false;
        if let Some(tile) = move_target(b, unit) {
            move_to(b, unit, tile);
        }
    });
}

fn tick_s3(b: &mut Battle, unit: usize, c: &Angelina) {
    let a = &b.actors()[unit];
    let active = a.active && a.alive && !a.hidden;
    let blocking = a.is_blocking();
    for (key, bonus, on) in [
        ("skill:aglna2:blocked", c.block_aspd, active && blocking),
        ("skill:aglna2:unblocked", c.free_aspd, active && !blocking),
    ] {
        if bonus != 0. {
            let a = b.actor_mut(unit);
            let present = a.buffs().iter().any(|f| f.key == key);
            if on && !present {
                a.put(Buff::new(key, json!({"aspd":bonus})));
            } else if !on && present {
                a.remove(key);
            }
        }
    }
    if active && c.air_slow > 0. {
        let keys = b.actors()[unit].range_keys().to_vec();
        for j in 0..b.actors().len() {
            let e = &b.actors()[j];
            if e.is_enemy() && e.alive && !e.hidden && e.is_flying() && b.body_in_keys(j, &keys) {
                b.apply_strongest(
                    j,
                    "aglna2:airSlow",
                    MOVE_CHECK * 2.,
                    Grant::unranked(c.air_slow), // the first one stays
                    // S3 slows movement by a percentage that adds to other movement-speed modifiers.
                    json!({"movePct": -c.air_slow}),
                    Some(unit),
                );
            }
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, unit| {
        let Some(c) = b.actors()[unit].unit_config::<Angelina>().cloned() else {
            return;
        };
        // The default attack and all three skills are ranged, with homing projectiles at 10 tiles/s.
        b.hooks_mut().on_before_attack.on_owned(
            unit,
            0,
            false,
            |b, i, _, _, profile| {
                if b.hook_owner() == Some(i) {
                    profile.ranged = true;
                    profile.projectile = Projectile::Orb;
                }
            },
        );
        if c.mode == 2 {
            b.set_dynamic_skill_grid(unit, anchored_grid);
        }
        if c.dance_atk > 0. || c.dance_heal > 0. {
            b.hold_aura_on(unit, Watch::ANYONE, move |b| dance(b, unit, c.dance_atk, c.dance_heal));
        }
        if c.mode == 2 {
            b.every_owned_effect(unit, MOVE_CHECK, false, move |b| {
                check_flight(b, unit);
                true
            });
        }
        b.hooks_mut().on_tick.on_owned(unit, 0, false, |b, _| {
            let dt = b.dt();
            let Some(unit) = b.hook_owner() else { return };
            tick_weightless(b, unit);
            play_clip(b, unit);
            // The chant starts before the skill opens; the engine has already reserved this window through
            // begin_left.
            let a = &b.actors()[unit];
            if a.skill_begin_left() > 0.
                && a.alive
                && !a.hidden
                && let Some(c) = a.unit_config::<Angelina>().filter(|c| c.mode == 1)
                && !a.buffs().iter().any(|f| f.key == CHANT)
            {
                let (levitate, groundbind) = (c.levitate, c.groundbind);
                let mut f = Buff::new(CHANT, Value::Null);
                f.left = a.skill_begin_left() + dt;
                f.flags = json!({"disarm":true,"invulnerable":true});
                b.actor_mut(unit).put(f);
                // Take off (10 frames), then emit the sweep during the chant.
                b.after_effect(10. * simcore_engine::engine::CLIP_FRAME, false, move |b| {
                    let a = &b.actors()[unit];
                    if a.alive && !a.hidden && a.skill_begin_left() > 0. {
                        glide(b, unit, levitate, groundbind);
                    }
                });
            }
            if let Some(c) = b.actors()[unit]
                .unit_config::<Angelina>()
                .filter(|c| c.mode == 2)
                .cloned()
            {
                tick_s3(b, unit, &c);
            }
        });
    });
    h.on_damage_taken
        .on(0, false, |b, target, hit, _| extra_damage(b, target, hit));
    h.on_dodge
        .on(0, false, |b, target, hit, _| extra_damage(b, target, hit));
    h.on_damage_hit.on(0, false, |b, target, hit| {
        let a = &b.actors()[target];
        if let Some(c) = a
            .unit_config::<Angelina>()
            .filter(|c| c.mode == 2 && a.active)
            && hit
                .source
                .is_some_and(|source| b.actors()[source].is_flying())
            && matches!(hit.kind, DamageType::Phys | DamageType::Arts)
            && !hit.tags.contains(&"dot")
        {
            hit.multiplier *= 1. - c.air_guard;
        }
    });
    h.on_before_status.on(0, false, |b, source, target, event| {
        if !source.is_some_and(|src| !b.actors()[src].is_enemy())
            && event.resistible
            && b.actors()[target]
                .buffs()
                .iter()
                .any(|f| f.key == CHANT || f.key == MOVE)
        {
            event.cancel = true;
        }
    });
    // Select S3 targets
    // anew for each strike.
    h.on_select_attack_targets.on(0, false, |b, unit, targets| {
        let a = &b.actors()[unit];
        let Some(c) = a
            .unit_config::<Angelina>()
            .filter(|c| a.active && c.mode == 2)
        else {
            return;
        };
        let (priority, _) = super::strike_targeting(b, unit);
        let mut list = b.range_targets_in_index_order(unit, false);
        for &j in a.blocked_enemies() {
            let e = &b.actors()[j];
            if e.alive && !e.hidden && !e.flag(Flag::Untargetable) && !list.contains(&j) {
                list.push(j);
            }
        }
        b.sort_enemy_targets(unit, &mut list, priority);
        let mut ground = 0;
        list.retain(|&j| {
            b.actors()[j].is_flying() || {
                ground += 1;
                ground <= c.ground_limit
            }
        });
        if !list.is_empty() {
            list.truncate(c.max_targets);
            *targets = list;
        }
    });
    h.on_skill_open.on(0, false, |b, unit, _| {
        let a = &b.actors()[unit];
        let Some(c) = a.unit_config::<Angelina>().cloned() else {
            return;
        };
        let key = format!("skill:{}", unit + 1);
        let mut f = a
            .buffs()
            .iter()
            .find(|f| f.key == key)
            .cloned()
            .unwrap_or_else(|| Buff::new(&key, Value::Null));
        f.flags = json!({"liftoff":true,"blockFly":true});
        b.actor_mut(unit).put(f);
        b.release(unit);
        let a = b.actor_mut(unit);
        a.remove(CLIP);
        a.content_mut().get_or_default::<Clip>().0 = c.mode != 1;
        if c.mode == 1 {
            b.actor_mut(unit).remove(CHANT);
        } else if c.mode == 2 {
            let a = b.actor_mut(unit);
            let origin = (a.tile(), a.dir.clone());
            let flight = a.content_mut().get_or_default::<Flight>();
            flight.origin = Some(origin);
            flight.activation += 1;
        }
    });
    // Skill end: before the skill's mods and range are removed.
    h.on_before_skill_cleanup.on(0, false, |b, unit| {
        let a = &b.actors()[unit];
        let Some(c) = a.unit_config::<Angelina>() else {
            return;
        };
        let mode = c.mode;
        b.actor_mut(unit).remove(CHANT);
        b.actor_mut(unit).remove(CLIP);
        if mode == 2 {
            b.actor_mut(unit).remove(MOVE);
            drop_marker(b, unit);
            let a = &b.actors()[unit];
            let origin = a
                .content()
                .get::<Flight>()
                .and_then(|f| f.origin.as_ref())
                .map(|(p, _)| *p);
            if let Some(tile) = origin
                && a.alive
                && !a.hidden
                && a.tile() != tile
            {
                b.move_redeploy(unit, tile, false);
            }
            let f = b.actor_mut(unit).content_mut().get_or_default::<Flight>();
            f.origin = None;
            f.moving = false;
            b.set_extra_range(unit, Vec::new());
        }
        b.release(unit);
        // The landing starts with the skill's end, before an attack of this very turn.
        let a = b.actor_mut(unit);
        a.content_mut().get_or_default::<Clip>().0 = a.alive;
        play_clip(b, unit);
    });
    h.on_death_context.on(0, false, |b, unit, reason, _, _| {
        if reason != DeathReason::Expired
            && b.actors()[unit]
                .unit_config::<Angelina>()
                .is_some_and(|c| c.mode == 2)
        {
            drop_marker(b, unit);
            b.set_extra_range(unit, Vec::new());
        }
    });
}
