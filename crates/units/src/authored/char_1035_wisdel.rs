use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Attr, Battle, Buff, DamageEvent, Flag, SkillActivation, SpGainOptions, SpSource,
};
use simcore_engine::engine::{EnemyTiles, TileCoverage};
use simcore_model::combat::Status;
use simcore_model::projectile_flight::flight;

pub(super) const SKILLS: &[&str] = &["skchr_wisdel_1", "skchr_wisdel_2", "skchr_wisdel_3"];
const SHADOW: &str = "token_10035_wisdel_wward";
// Splash radii in tiles (normal attack, S1, S3), the most shadows at once, and a default grid.
const SPLASH: f64 = 0.9;
const S1_SPLASH: f64 = 1.1;
const S3_SPLASH: f64 = 2.5;
const SHADOW_CAP: usize = 3;
const X5: &[[i32; 2]] = &[[1, 0], [0, -1], [0, 0], [0, 1], [-1, 0]];

#[derive(Debug, Clone, Copy)]
enum Mode {
    Bind {
        stun: f64,
        shock: f64,
    },
    Overload {
        scale: f64,
    },
    Dawn {
        probability: f64,
        shadows: usize,
        sp: f64,
    },
}

#[derive(Debug, Clone, Copy)]
struct Kit {
    mode: Mode,
    main: f64,
    shocks: usize,
    shock_scale: f64,
    probability: f64,
    bomb_scale: f64,
    bomb_stun: f64,
    bomb_radius: f64,
}

#[derive(Debug, Clone, Copy)]
struct Shadow {
    sluggish: f64,
    sp_min: f64,
    sp_max: f64,
}

#[derive(Debug, Default)]
struct ShadowTarget(Option<usize>);

#[derive(Debug, Default)]
struct Overloaded(bool);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let tb = &d["traitBb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let bb = &d["skill"]["bb"];
    let shock_scale = n(tb, "attack@append_atk_scale", 0.5);
    let shocks = if n(tb, "attack@enable_third_attack", 0.) > 0. {
        2
    } else {
        (n(tb, "attack@times", 2.).floor() - 1.).max(1.) as usize
    };
    u.profile.splash_radius = SPLASH;
    u.profile.aftershocks = None;
    let mode = match s.id.as_str() {
        "skchr_wisdel_1" => {
            s.kind = instant_kind(s.charges);
            s.attack.enabled = true;
            s.attack.splash_radius = Some(S1_SPLASH);
            Mode::Bind {
                stun: n(bb, "stun_duration", 0.),
                shock: n(bb, "append_atk_scale", shock_scale),
            }
        }
        "skchr_wisdel_2" => {
            push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(
                &mut s.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
            s.max_targets = Some(3);
            Mode::Overload {
                scale: n(bb, "attack@atk_scale_ol", 1.),
            }
        }
        "skchr_wisdel_3" => {
            s.kind = SkillKind::Ammo;
            s.ammo = n(bb, "attack@trigger_time", 6.).floor().max(1.) as usize;
            push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(
                &mut s.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
            // The base can_hit_fly remains false and only Dawn's skill profile opens airborne targets.
            u.profile.ground_only = false;
            s.attack.enabled = true;
            s.attack.can_hit_fly = Some(true);
            s.attack.splash_radius = Some(S3_SPLASH);
            s.attack.attack_scale = Some(n(bb, "attack@atk_scale_3", 1.));
            Mode::Dawn {
                probability: n(bb, "attack@prob", 1.),
                shadows: n(bb, "max_cnt", 1.).floor().max(0.) as usize,
                sp: n(bb, "sp", 0.),
            }
        }
        _ => return Err("invalid Wiš'adel skill".into()),
    };
    u.kit_config = Some(std::sync::Arc::new(Kit {
        mode,
        main: n(t0, "attack@main_atk_scale", 1.),
        shocks,
        shock_scale,
        probability: n(t0, "attack@prob", 0.),
        bomb_scale: n(t0, "attack@bomb_atk_scale", 0.),
        bomb_stun: n(t0, "attack@stun", 0.),
        bomb_radius: n(t0, "attack@range_radius", 1.1),
    }));
    Ok(())
}

fn cfg(b: &Battle, unit: usize) -> Option<Kit> {
    b.actors()[unit].unit_config::<Kit>().copied()
}

fn live(b: &Battle, unit: usize) -> bool {
    b.actors()[unit].alive && !b.actors()[unit].hidden
}

fn has_hp(b: &Battle, unit: usize) -> bool {
    b.actors()[unit].alive && b.actors()[unit].hp() > 0.
}

fn mark_key(host: usize) -> String {
    format!("wisdel:mark:{}", host + 1)
}

fn camo_key(token: usize) -> String {
    format!("wisdel:camou:{}", token + 1)
}

fn marked(b: &Battle, target: usize, key: &str) -> bool {
    b.actors()[target].buffs.iter().any(|v| v.key == key)
}

fn mark(b: &mut Battle, host: usize, target: usize) {
    if !live(b, host) || !b.actors()[target].is_enemy() || !b.actors()[target].alive {
        return;
    }
    let key = mark_key(host);
    if !marked(b, target, &key) {
        let mut buff = Buff::new(&key, Value::Null);
        buff.source = Some(host);
        b.actor_mut(target).put(buff);
    }
}

fn blast(b: &mut Battle, host: usize, target: usize, kit: Kit) {
    b.actor_mut(target).remove(&mark_key(host));
    let centre = b.actors()[target].position();
    // The shock hits enemies whose centre lies within the radius.
    let foes = b.centre_foes_in_radius(centre, kit.bomb_radius);
    for enemy in foes {
        let a = &b.actors()[host];
        let mut event = DamageEvent::new(
            Some(host),
            DamageType::Phys,
            a.s.atk * kit.bomb_scale * a.mul(Attr::AtkScaleMul),
        );
        event.off_target = true;
        event.tags.push("wisdel:bomb");
        b.deal_damage(enemy, event);
        if kit.bomb_stun > 0. && has_hp(b, enemy) {
            b.status(host, enemy, Status::Stun, kit.bomb_stun);
        }
    }
}

fn load_shadow(u: &mut UnitContent, def: &Value) {
    let bb = &def["skill"]["bb"];
    let lo = n(bb, "sp_min", 0.).floor();
    u.kit_config = Some(std::sync::Arc::new(Shadow {
        sluggish: n(bb, "sluggish", 0.),
        sp_min: lo,
        sp_max: n(bb, "sp_max", lo + 1.).floor(),
    }));
    u.profile.no_attack = true;
    u.install_owned_hooks = Some(install_shadow);
    u.initial_token_flags
        .before
        .push(("trait:abnormal", json!({"noHeal":true})));
    if let Ok(mut skill) = skill_definition(&def["skill"]) {
        skill.kind = SkillKind::Instant;
        skill.rule = SkillTrigger::Never;
        u.skill = Some(skill);
    }
}

fn summon(b: &mut Battle, host: usize, count: usize, sp: f64) {
    let standing = b
        .actors()
        .iter()
        .filter(|a| a.alive && a.summon_owner() == Some(host) && a.key() == SHADOW)
        .count();
    for i in 0..count.min(SHADOW_CAP.saturating_sub(standing)) {
        let (r, c) = b.actors()[host].tile();
        let tile = b
            .range_tiles_of(host)
            .filter(|&tile| {
                b.on_field_board(tile, false)
                    && b.battlefield().can_stand_ranged(tile)
                    && !b.reserved(tile, None)
            })
            .min_by_key(|&(y, x)| ((r - y).pow(2) + (c - x).pow(2), y, x));
        let Some(token) = tile.and_then(|tile| b.spawn_kit_token(host, SHADOW, tile, load_shadow))
        else {
            break;
        };
        if i == 0 && sp > 0. {
            b.gain_skill_points(token, sp, SpSource::Init, SpGainOptions::IGNORE_LOCK);
        }
        if live(b, host)
            // An isolated owner gets no camouflage.
            && !b.actors()[host].is_isolated()
            && b.tiles_in_grid(token, X5)
                .any(|tile| tile == b.actors()[host].tile())
        {
            let mut buff = Buff::new(&camo_key(token), Value::Null);
            buff.source = Some(token);
            buff.flags = json!({"camou":true});
            b.actor_mut(host).put(buff);
        }
    }
}

// The shadow owns its tick listener, installed when the shadow is made, so it runs after the listeners
// installed with the roster (a 共振装置's trigger in the same tick, say).
fn install_shadow(b: &mut Battle, token: usize) {
    b.hooks_mut().on_tick.on_owned(token, 0, false, |b, _| {
        let Some(token) = b.hook_owner() else { return };
        if b.actors()[token].unit_config::<Shadow>().is_some()
            && let Some(host) = b.actors()[token].summon_owner()
        {
            try_shadow_cast(b, token, host);
        }
    });
}

fn try_shadow_cast(b: &mut Battle, token: usize, host: usize) {
    let actor = &b.actors()[token];
    if !b.skill_ready(token)
        || actor.active
        || !actor.can_act()
        || actor.flag(Flag::Silence)
        || !live(b, host)
    {
        return;
    }
    let mut targets = b.enemies_on_tiles(
        EnemyTiles::RangeKeys(b.actors()[host].range_keys()),
        TileCoverage::Collider,
        false,
    );
    let key = mark_key(host);
    b.sort_enemy_targets(token, &mut targets, None);
    let Some(target) = targets
        .iter()
        .copied()
        .find(|&i| !marked(b, i, &key))
        .or_else(|| targets.first().copied())
    else {
        return;
    };
    b.actor_mut(token)
        .content_mut()
        .insert(ShadowTarget(Some(target)));
    b.activate_ready_skill(token, SkillActivation::Explicit);
}

fn shadow_hit(b: &mut Battle, token: usize, host: usize, kit: Shadow) {
    let target = b
        .actor_mut(token)
        .content_mut()
        .get_or_default::<ShadowTarget>()
        .0
        .take();
    if let Some(enemy) = target.filter(|&i| b.actors()[i].alive) {
        let a = &b.actors()[token];
        let mut hit = DamageEvent::new(
            Some(token),
            DamageType::Arts,
            a.s.atk * a.mul(Attr::AtkScaleMul),
        );
        hit.is_skill = true;
        hit.tags = vec!["skill", "wisdel:shadow"];
        b.deal_damage(enemy, hit);
        if has_hp(b, enemy) {
            if kit.sluggish > 0. {
                b.status(token, enemy, Status::Sluggish, kit.sluggish);
            }
            mark(b, host, enemy);
        }
    }
}

/// Grant the summon's SP at skill end,
/// after the cast spends its initial SP.
fn shadow_refill(b: &mut Battle, token: usize, kit: Shadow) {
    let sp = kit.sp_min + (b.rng_draw() * (kit.sp_max - kit.sp_min).max(1.)).floor();
    if sp > 0. {
        b.gain_skill_points(token, sp, SpSource::Init, SpGainOptions::IGNORE_LOCK);
    }
}

fn skill_stun(b: &mut Battle, host: usize, target: usize, is_skill: bool) {
    if let Some(Kit {
        mode: Mode::Bind { stun, .. },
        ..
    }) = cfg(b, host)
        && is_skill
        && stun > 0.
        && b.actors()[target].is_enemy()
        && has_hp(b, target)
    {
        b.status(host, target, Status::Stun, stun);
    }
}

fn overloaded(b: &Battle, unit: usize) -> bool {
    b.actors()[unit]
        .content()
        .get::<Overloaded>()
        .is_some_and(|s| s.0)
}

pub(super) fn install(h: &mut Hooks) {
    // The talent waits for the end of her entrance.
    h.on_located.on(0, false, |b, host, _| {
        if cfg(b, host).is_some() {
            summon(b, host, 1, 0.);
        }
    });
    h.on_death.on(0, false, |b, unit| {
        if cfg(b, unit).is_some() {
            let key = mark_key(unit);
            // Includes enemies fallen this tick.
            for i in 0..b.actors().len() {
                if b.in_enemy_list(i) {
                    b.actor_mut(i).remove(&key);
                }
            }
        } else if b.actors()[unit].unit_config::<Shadow>().is_some()
            && let Some(host) = b.actors()[unit].summon_owner()
        {
            b.actor_mut(host).remove(&camo_key(unit));
        }
    });
    h.on_skill_open
        .on(0, false, |b, unit, _| match cfg(b, unit).map(|c| c.mode) {
            Some(Mode::Dawn { shadows, sp, .. }) => summon(b, unit, shadows, sp),
            Some(Mode::Overload { .. }) => {
                b.actor_mut(unit).content_mut().insert(Overloaded(false))
            }
            _ => {
                if let Some(kit) = b.actors()[unit].unit_config::<Shadow>().copied()
                    && let Some(host) = b.actors()[unit].summon_owner()
                {
                    shadow_hit(b, unit, host, kit);
                }
            }
        });
    h.on_skill_end.on(0, false, |b, unit, _| {
        if let Some(kit) = b.actors()[unit].unit_config::<Shadow>().copied()
            && b.actors()[unit].summon_owner().is_some()
        {
            shadow_refill(b, unit, kit);
        }
    });
    h.on_skill_tick.on_kit::<Kit>(|b, unit, skill| {
        if cfg(b, unit).is_some_and(|c| matches!(c.mode, Mode::Overload { .. }))
            && !overloaded(b, unit)
            && b.actors()[unit].time_left <= skill.duration * 0.5 + 1e-9
        {
            b.switch_attack_mode(unit, 2);
            b.actor_mut(unit)
                .content_mut()
                .get_or_default::<Overloaded>()
                .0 = true;
        }
    });
    // The overload attack selects one target before each spell
    // (modeVolley). Its damage scale stays with the attack.
    h.on_before_attack
        .on(-100, false, |b, unit, _, is_skill, profile| {
            if let Some(Kit {
                mode: Mode::Overload { scale },
                ..
            }) = cfg(b, unit)
                && is_skill
                && overloaded(b, unit)
            {
                profile.attack_scale = scale;
            }
        });
    h.on_select_attack_targets
        .on(-100, false, |b, unit, targets| {
            if !matches!(
                cfg(b, unit),
                Some(Kit {
                    mode: Mode::Overload { .. },
                    ..
                })
            ) || !b.actors()[unit].active
                || !overloaded(b, unit)
            {
                return;
            }
            let mut pool = b.unsorted_range_targets(unit);
            for &i in b.actors()[unit].blocked_enemies() {
                let a = &b.actors()[i];
                if !pool.contains(&i)
                    && a.is_area_target()
                    && !a.is_flying()
                    && !a.flag(Flag::Sleep)
                {
                    pool.push(i);
                }
            }
            if !pool.is_empty() {
                targets.clear();
                targets.push(pool[(b.rng_draw() * pool.len() as f64).floor() as usize]);
            }
        });
    // attack@main_atk_scale: the attack's main target only. The engine's splash hits are attacks of NORMAL type too
    // now, marked off_target.
    h.on_damage_hit.on(0, false, |b, _, hit| {
        if hit.is_attack
            && hit.attack_type == AttackType::Normal
            && !hit.off_target
            && let Some(c) = hit.source.and_then(|i| cfg(b, i))
        {
            hit.amount *= c.main;
        }
    });
    h.on_main_attack_hit.on(0, false, |b, host, target, hit| {
        if cfg(b, host).is_some() {
            mark(b, host, target);
            skill_stun(b, host, target, hit.is_skill());
        }
    });
    h.on_splash_attack_hit.on(0, false, |b, host, target, hit| {
        skill_stun(b, host, target, hit.is_skill());
    });
    h.on_attack_landed.on(0, false, |b, host, point, hit| {
        let Some(kit) = cfg(b, host) else { return };
        let (extra, shock, radius, probability): (&[&str], _, _, _) = match (kit.mode, hit.is_skill()) {
            // S1 throws two more shocks with the bolt. The stun comes on arrival only.
            (Mode::Bind { shock, .. }, true) => (
                &["projectile_chr_wisdel_s1_shock", "projectile_chr_wisdel_s1_shock2"],
                shock,
                S1_SPLASH,
                kit.probability,
            ),
            (Mode::Dawn { probability, .. }, true) => {
                (&[], kit.shock_scale, S3_SPLASH, probability)
            }
            _ => (&[], kit.shock_scale, SPLASH, kit.probability),
        };
        // Every bolt of hers carries its own shocks and lets them go together as it stops.
        let own = std::iter::repeat_n("projectile_chr_wisdel_default", kit.shocks);
        for projectile in own.chain(extra.iter().copied()) {
            b.after_effect(flight(projectile).stay, false, move |b| {
                let foes = b.foes_overlapping_circle(point, radius);
                for target in foes {
                    if b.actors()[target].is_flying() {
                        continue;
                    }
                    let boost = if hit.main_target() == Some(target) {
                        kit.main
                    } else {
                        1.
                    };
                    let a = &b.actors()[host];
                    let amount =
                        a.s.atk * hit.attack_scale() * shock * boost * a.mul(Attr::AtkScaleMul);
                    let mut event = DamageEvent::new(Some(host), DamageType::Phys, amount);
                    event.off_target = true;
                    event.is_skill = hit.is_skill();
                    event.tags = vec!["aftershock", "wisdel:shock"];
                    b.deal_damage(target, event);
                    if !has_hp(b, target) {
                        continue;
                    }
                    if probability > 0.
                        && marked(b, target, &mark_key(host))
                        && (probability >= 1. || b.rng_draw() < probability)
                    {
                        blast(b, host, target, kit);
                    }
                }
            });
        }
    });
}
