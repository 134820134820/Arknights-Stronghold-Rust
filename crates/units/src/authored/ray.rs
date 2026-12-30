use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Flag, PushDirection, SkillActivation};
use simcore_engine::engine::{SpGainOptions, SpSource};
use simcore_model::math::hypot;

pub(super) const SKILLS: &[&str] = &["skchr_ray_1", "skchr_ray_2", "skchr_ray_3"];
const BEAST: &str = "token_10034_ray_sndbst";

#[derive(Debug, Clone, Copy)]
struct Hunter {
    mode: usize,
    max: usize,
    extra: usize,
    scale: f64,
    bat: f64,
    reload: f64,
    trance: f64,
    cap: usize,
    area_damage: f64,
    collect: usize,
    force: f64,
    bind: f64,
    sp: f64,
    respawn: f64,
}
#[derive(Debug, Clone, Copy)]
struct Beast {
    life: f64,
    collect: usize,
    respawn: f64,
}
#[derive(Debug, Default)]
struct Magazine {
    ammo: usize,
    bonus: usize,
    reloading: bool,
    just_reloaded: bool,
    fill: bool,
    killed: bool,
    beast: Option<usize>,
    bullets: usize,
    last_volley: Option<u32>,
    target: Option<usize>,
    stacks: usize,
}
fn magazine(b: &mut Battle, i: usize) -> &mut Magazine {
    b.actor_mut(i).content_mut().get_or_default::<Magazine>()
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let mode = skill_index(SKILLS, &k.id).ok_or_else(|| format!("unknown kit skill {}", k.id))? + 1;
    let s = &d["skill"];
    let bb = &s["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"];
    let c = Hunter {
        mode,
        max: n(tb, "value", 8.).max(1.) as usize,
        extra: n(tb, "extra_add", 0.).max(0.) as usize,
        scale: n(tb, "atk_scale", 1.2),
        bat: u.stats.bat,
        reload: n(bb, "reload_interval", 0.),
        trance: n(&t[1]["bb"], "atk", 0.),
        cap: n(&t[1]["bb"], "max_stack_cnt", 3.).max(1.) as usize,
        area_damage: n(&t[0]["bb"], "damage_scale", 0.),
        collect: n(bb, "cnt", 1.).max(0.) as usize,
        force: n(bb, "force", 1.),
        bind: n(bb, "attack@unmove_duration", 2.),
        sp: n(bb, "sp", 0.),
        respawn: (1. + n(bb, "respawn_time", 0.)).max(0.),
    };
    match mode {
        1 => {
            k.kind = instant_kind(k.charges);
            k.attack.enabled = true;
            k.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        2 => {
            k.kind = SkillKind::Toggle;
            k.rule = SkillTrigger::SpFull;
            push_mod(&mut k.mods, "atkPct", n(bb, "atk", 0.));
            k.range = grid(&s["rangeGrid"]);
        }
        _ => {
            k.kind = SkillKind::Duration;
            k.attack.enabled = true;
            k.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
            k.range = grid(&s["rangeGrid"]);
        }
    }
    u.kit_config = Some(std::sync::Arc::new(c));
    u.board_token = Some(sandbeast_kit);
    u.after_reload = Some(|state| state.get::<Magazine>().is_some_and(|m| m.just_reloaded));
    Ok(())
}
fn sandbeast_kit(host: &UnitContent, u: &mut UnitContent, d: &Value) -> Result<bool, String> {
    if u.id != BEAST {
        return Ok(false);
    }
    let life = d["talents"]
        .as_array()
        .and_then(|a| a.iter().find_map(|t| t["bb"]["duration"].as_f64()))
        .unwrap_or(25.);
    let max = host
        .kit_config
        .as_ref()
        .and_then(|x| x.downcast_ref::<Hunter>())
        .map_or(8, |c| c.max);
    u.profile.no_attack = true;
    u.skill = None;
    u.initial_token_flags
        .after
        .push(("ray:sandbeast", json!({"invulnerable":true,"noHeal":true})));
    u.kit_config = Some(std::sync::Arc::new(Beast {
        life,
        collect: n(&d["traitBb"], "value", max as f64).max(1.) as usize,
        respawn: u.stats.respawn_time,
    }));
    Ok(true)
}
fn beast(b: &Battle, i: usize) -> Option<usize> {
    b.actors()[i].content.get::<Magazine>()?.beast
}
fn in_area(b: &Battle, j: usize) -> bool {
    b.actors().iter().enumerate().any(|(t, a)| {
        a.alive && !a.hidden && a.unit_config::<Beast>().is_some() && b.body_in_current_range(t, j)
    })
}
fn area_keys(b: &Battle, i: usize) -> Vec<usize> {
    beast(b, i).into_iter().collect()
}
// S3 changes the reload time while it is active.
fn reload_interval(b: &Battle, i: usize, c: Hunter) -> f64 {
    (c.bat
        + if c.mode == 3 && b.actors()[i].active {
            c.reload
        } else {
            0.
        })
    .max(0.05)
}
// Reloading from an empty magazine loads `extra` more rounds.
fn start_reload(b: &mut Battle, i: usize, c: Hunter) {
    let cd = reload_interval(b, i, c);
    let m = magazine(b, i);
    m.reloading = true;
    if m.ammo == 0 {
        m.bonus += c.extra;
    }
    b.actor_mut(i).set_attack_timing(cd, None);
}
fn finish_reload(m: &mut Magazine, c: Hunter) {
    m.reloading = false;
    m.just_reloaded = true;
    m.ammo = (m.ammo + 1 + std::mem::take(&mut m.bonus)).min(c.max);
}
// Each deployment starts with a full magazine and no 入神 stacks.
fn reset_trait(b: &mut Battle, i: usize, c: Hunter) {
    let m = magazine(b, i);
    m.ammo = c.max;
    m.bonus = 0;
    m.fill = false;
    m.reloading = false;
    m.just_reloaded = false;
    m.stacks = 0;
    m.target = None;
}
fn can_attack(b: &mut Battle, i: usize) -> bool {
    // The pre-movement target check comes before the unit's turn.
    // Only enter/complete a reload when the attack is actually ready.
    if !b.actors()[i].attack_ready() {
        return true;
    }
    let c = *b.actors()[i].unit_config::<Hunter>().unwrap();
    let m = magazine(b, i);
    if m.reloading {
        finish_reload(m, c);
    }
    if m.fill && m.ammo < c.max {
        start_reload(b, i, c);
        return false;
    }
    m.fill = false;
    if m.ammo == 0 || (m.ammo < c.max && acquire_candidates(b, i, None).is_empty()) {
        start_reload(b, i, c);
        return false;
    }
    true
}
fn deploy_beast(b: &mut Battle, i: usize, c: Beast) {
    let Some(o) = b.actors()[i].summon_owner() else {
        return;
    };
    let m = magazine(b, o);
    m.beast = Some(i);
    m.last_volley = None;
    m.bullets = 0;
    let tiles = b.range_tiles_of(i).collect();
    b.set_extra_range(o, tiles);
    b.start_token_countdown(i, c.life);
}
fn respawn_mul(b: &Battle, o: usize) -> f64 {
    let a = &b.actors()[o];
    let c = a.unit_config::<Hunter>().unwrap();
    if a.active && c.mode == 2 {
        c.respawn
    } else {
        1.
    }
}
fn leave_beast(b: &mut Battle, i: usize, c: Beast) {
    let Some((o, &hunter)) = summon_owner_config::<Hunter>(b, i) else {
        return;
    };
    if beast(b, o) == Some(i) {
        magazine(b, o).beast = None;
        b.set_extra_range(o, vec![]);
    }
    let up = b.actors()[o].alive;
    let m = magazine(b, o);
    if hunter.mode == 2 && m.bullets > 0 && up {
        let empty = if m.ammo == 0 { hunter.extra } else { 0 };
        m.ammo = (m.ammo + empty + m.bullets.min(c.collect)).min(hunter.max);
    }
    m.bullets = 0;
    let period = c.respawn * respawn_mul(b, o);
    b.respawn_hand_token_after(i, period);
}
// S1's hit: a kill adds `collect` rounds to the next reload.
fn special_hit(b: &mut Battle, o: usize, j: usize, c: Hunter) {
    if !b.actors()[j].alive {
        magazine(b, o).bonus += c.collect;
        return;
    }
    let a = &b.actors()[o];
    let e = &b.actors()[j];
    let (dx, dy) = (e.x - a.x, e.y - a.y);
    let dist = hypot(dx, dy);
    let fwd = match a.dir.as_str() {
        "UP" => dy,
        "DOWN" => -dy,
        "LEFT" => -dx,
        _ => dx,
    };
    if dist >= 0.25 && fwd >= dist * std::f64::consts::FRAC_1_SQRT_2 {
        b.push_enemy(o, j, c.force, PushDirection::FixedFacing, false);
    } else {
        b.push_enemy(o, j, c.force - 1., PushDirection::Away, false);
    }
}
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Hunter>().copied() {
            reset_trait(b, i, c);
            b.set_attack_action(i, can_attack);
            b.set_skill_trigger_areas(i, area_keys, true, None);
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Hunter>().copied() {
            reset_trait(b, i, c);
        } else if let Some(c) = b.actors()[i].unit_config::<Beast>().copied() {
            deploy_beast(b, i, c);
        }
    });
    h.on_death.on(-10, false, |b, i| {
        if b.actors()[i].unit_config::<Hunter>().is_some() {
            b.withdraw_owned_devices(i);
        } else if let Some(c) = b.actors()[i].unit_config::<Beast>().copied() {
            leave_beast(b, i, c);
        }
    });
    // Choose fresh targets for each
    // strike in every attack mode.
    h.on_select_attack_targets.on(10, false, |b, i, targets| {
        if targets.is_empty() || b.actors()[i].unit_config::<Hunter>().is_none() {
            return;
        }
        let mut all = b.attack_candidates(i, super::strike_targeting(b, i).0);
        if !all.iter().any(|&j| in_area(b, j)) {
            return;
        }
        all.sort_by_key(|&j| {
            if b.actors()[j].blocker() == Some(i) {
                0
            } else if in_area(b, j) {
                1
            } else {
                2
            }
        });
        all.truncate(targets.len());
        *targets = all;
    });
    h.on_before_attack.on(-10, false, |b, i, targets, _, _| {
        let Some(c) = b.actors()[i]
            .unit_config::<Hunter>()
            .copied()
            .filter(|c| c.trance > 0.)
        else {
            return;
        };
        let Some(&j) = targets.first() else { return };
        let m = magazine(b, i);
        if m.target != Some(j) {
            m.target = Some(j);
            m.stacks = 0;
        }
        m.stacks = (m.stacks + 1).min(c.cap);
        let v = Buff::new(
            "talent:ray:trance",
            json!({"atkPct":c.trance*m.stacks as f64}),
        );
        b.actor_mut(i).put(v);
    });
    h.on_attack_scale.from_kit::<Hunter>(0, false, |b, i, amount| {
        if let Some(c) = b.actors()[i].unit_config::<Hunter>() {
            *amount *= c.scale;
        }
    });
    h.on_attack.on(0, false, |b, i, _, skill, _| {
        let Some(mode) = b.actors()[i].unit_config::<Hunter>().map(|c| c.mode) else {
            return;
        };
        // Any shot uses up the reloaded state.
        let m = magazine(b, i);
        let reloaded = std::mem::take(&mut m.just_reloaded);
        if mode != 1 || !skill {
            m.ammo = m.ammo.saturating_sub(1);
        }
        // After the reloaded shot, the next one is a first attack again and plays the full opening animation.
        if reloaded {
            b.actor_mut(i).restart_attack_streak();
        }
    });
    h.on_damage_hit.from_kit::<Hunter>(0, false, |b, j, d| {
        let Some(i) = d.source else { return };
        if let Some(area_damage) = b.actors()[i].unit_config::<Hunter>().map(|c| c.area_damage)
            && b.actors()[j].is_enemy()
            && d.kind == DamageType::Phys
            && in_area(b, j)
        {
            d.multiplier *= 1. + area_damage;
        }
    });
    h.on_damage_taken.from_kit::<Hunter>(0, false, |b, j, d, _| {
        let Some(i) = d.source else { return };
        if d.is_attack()
            && d.is_skill
            && b.actors()[j].is_enemy()
            && b.actors()[i]
                .unit_config::<Hunter>()
                .is_some_and(|c| c.mode == 2)
            && beast(b, i).is_some()
            && in_area(b, j)
        {
            let m = magazine(b, i);
            if d.source_attack().is_none() || d.source_attack() != m.last_volley {
                m.last_volley = d.source_attack();
                m.bullets += 1;
            }
        }
    });
    h.on_attack_buffs.on(0, false, |b, i, j, hit| {
        if !hit.is_skill() {
            return;
        }
        if let Some(c) = b.actors()[i].unit_config::<Hunter>().copied() {
            if c.mode == 1 {
                special_hit(b, i, j, c);
            } else if c.mode == 3 && b.actors()[j].alive {
                b.status(i, j, Status::Bind, c.bind);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Hunter>().copied() {
            if c.mode == 3 {
                let m = magazine(b, i);
                m.fill = true;
                m.killed = false;
                let cd = if m.reloading {
                    b.actors()[i]
                        .attack_cooldown()
                        .min(reload_interval(b, i, c))
                } else {
                    0.
                };
                b.actor_mut(i).set_attack_timing(cd, None);
            }
        }
    });
    h.on_kill_victim.on(0, false, |b, killer, _| {
        let Some(i) = killer else { return };
        if b.actors()[i].active
            && b.actors()[i]
                .unit_config::<Hunter>()
                .is_some_and(|c| c.mode == 3)
        {
            magazine(b, i).killed = true;
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i]
            .unit_config::<Hunter>()
            .copied()
            .filter(|c| c.mode == 3)
        {
            let m = magazine(b, i);
            m.fill = false;
            if std::mem::take(&mut m.killed) && b.actors()[i].alive {
                b.gain_skill_points(i, c.sp, SpSource::Init, SpGainOptions::IGNORE_LOCK);
            }
        }
    });
    on_kit_tick::<Hunter>(h, |b, _, slots| {
        for &i in slots {
            let a = &b.actors()[i];
            if a.unit_config::<Hunter>().is_some_and(|c| c.mode == 1)
                && a.can_act()
                && a.content.get::<Magazine>().is_some_and(|m| m.ammo == 0)
                && b.auto_skill_ready(i)
                && !a.flag(Flag::Disarm)
                && !a.flag(Flag::Silence)
                && !acquire_candidates(b, i, None).is_empty()
            {
                b.activate_ready_skill(i, SkillActivation::Explicit);
            }
        }
    });
}
