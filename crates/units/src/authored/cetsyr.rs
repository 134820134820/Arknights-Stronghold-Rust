use super::*;
use radian::NoInspire;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, DamageEvent, Flag};
use simcore_engine::math::{cos, hypot, sin};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_cetsyr_1", "skchr_cetsyr_2", "skchr_cetsyr_3"];
#[derive(Debug, Clone, Copy)]
struct Bard {
    ratio: f64,
    active_ratio: f64,
    count: usize,
    radius: f64,
    speed: f64,
    cooldown: f64,
    active_cooldown: f64,
    duration: f64,
    mul: f64,
    heal: f64,
    resist: f64,
    skill: CetsyrSkill,
    module_atk: f64,
    module_count: usize,
}

#[derive(Debug, Clone, Copy)]
enum CetsyrSkill {
    Past,
    Future {
        count: usize,
        speed: f64,
        radius: f64,
        damage: f64,
        bind: f64,
        inspire: f64,
    },
    Present {
        inspire: f64,
        interval: f64,
    },
}

#[derive(Debug, Default)]
struct Motes {
    ready: Vec<f64>,
    launched: f64,
    redistribute: f64,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"][0]["bb"];
    let bb = &d["skill"]["bb"];
    let module = &d["moduleTalents"];
    let skill = match k.id.as_str() {
        "skchr_cetsyr_1" => {
            k.kind = SkillKind::Toggle;
            k.rule = SkillTrigger::SpFull;
            CetsyrSkill::Past
        }
        "skchr_cetsyr_2" => CetsyrSkill::Future {
            count: n(bb, "extra_cnt", 6.) as usize,
            speed: n(bb, "dynamic_spd", 0.9),
            radius: n(bb, "outside_radius", 2.),
            damage: n(bb, "atk_scale", 2.2),
            bind: n(bb, "unmoveable_duration", 3.),
            inspire: n(bb, "attack@atk", 0.65),
        },
        "skchr_cetsyr_3" => {
            // A bard never selects a healing attack. Keep ally HP reads lazy when casting Inspire.
            u.profile.damage = DamageType::None;
            k.range = grid(&d["skill"]["rangeGrid"]);
            CetsyrSkill::Present {
                inspire: n(bb, "max_hp", 0.65),
                interval: n(bb, "attack@cetsyr_s_3[cal_hp_ratio].interval", 2.).max(0.5),
            }
        }
        _ => return Err(format!("unsupported Cetsyr skill {}", k.id)),
    };
    let ratio = n(&d["traitBb"], "attack@atk_to_hp_recovery_ratio", 0.1);
    u.profile.trait_behavior = None; // The kit supplies the active-skill ratio.
    u.install_owned_hooks = Some(install_cetsyr);
    u.kit_config = Some(Rc::new(Bard {
        ratio,
        active_ratio: n(bb, "attack@atk_to_hp_recovery_ratio", ratio),
        count: n(t, "cnt", 3.).floor() as usize,
        radius: n(t, "range_radius", 1.15),
        speed: n(t, "dynamic_spd", 30.) * std::f64::consts::PI / 180.,
        cooldown: n(t, "cooldown", 6.),
        active_cooldown: n(bb, "talent_cool_down", 3.),
        duration: n(t, "talent_duration", 6.),
        mul: n(t, "attack@trait_mul", 1.5),
        heal: n(t, "heal_scale", 0.),
        resist: n(&d["namedTalents"][1]["bb"], "damage_resistance", 0.1),
        skill,
        module_atk: n(module, "atk", 0.),
        module_count: n(module, "cnt", 2.) as usize,
    }));
    Ok(())
}
fn orbit(b: &mut Battle, i: usize, c: Bard, key: &str) {
    let a = &b.actors()[i];
    if !a.alive || a.hidden || (a.active && matches!(c.skill, CetsyrSkill::Future { .. })) {
        return;
    }
    let (fx, fy) = match a.dir.as_str() {
        "UP" => (0., 1.),
        "DOWN" => (0., -1.),
        "LEFT" => (-1., 0.),
        _ => (1., 0.),
    };
    let (x, y) = a.position();
    let time = b.time();
    let t = time - a.deployed_at();
    let keep = a.active && matches!(c.skill, CetsyrSkill::Present { .. });
    let cd = if a.active && matches!(c.skill, CetsyrSkill::Past) {
        c.active_cooldown
    } else {
        c.cooldown
    };
    let Some(state) = a.content.get::<Motes>() else {
        return;
    };
    let count = state.ready.len();
    for k in 0..count {
        if b.actors()[i]
            .content
            .get::<Motes>()
            .is_some_and(|m| m.ready[k] > time + 1e-9)
        {
            continue;
        }
        let angle = c.speed * t + (2. * std::f64::consts::PI * k as f64) / count as f64;
        let mx = x + c.radius * (fx * cos(angle) - fy * sin(angle));
        let my = y + c.radius * (fy * cos(angle) + fx * sin(angle));
        let mut best = None;
        let mut dist = f64::INFINITY;
        for (j, ally) in b.actors().iter().enumerate() {
            if j == i
                || !ally.is_operator()
                || !ally.alive
                || ally.hidden
                || ally.flag(Flag::Isolated)
                || ally.buffs.iter().any(|f| f.key == key)
            {
                continue;
            }
            let dd = hypot(ally.x - mx, ally.y - my);
            if dd <= 0.4 + 1e-9 && dd < dist {
                best = Some(j);
                dist = dd;
            }
        }
        if let Some(j) = best {
            if !keep {
                b.actor_mut(i).content_mut().get_or_default::<Motes>().ready[k] = time + cd;
            }
            let mut f = Buff::new(key, Value::Null);
            f.left = c.duration;
            f.source = Some(i);
            b.actor_mut(j).put(f);
            if c.heal > 0. {
                b.heal(i, j, b.actors()[i].attack() * c.heal, false);
            }
        }
    }
}
/// While S2 or S3 runs, the allies in her range, not herself, are inspired: S2 adds a share of her
/// ATK, S3 a share of her max HP. The bonus ends when an ally leaves the range (radian::encourage).
fn encourage(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Bard>().copied() else {
        return;
    };
    let grant = match c.skill {
        CetsyrSkill::Past => return,
        CetsyrSkill::Future { inspire, .. } => (0, inspire, a.attack()),
        CetsyrSkill::Present { inspire, .. } => (2, inspire, a.max_hp()),
    };
    let on = a.alive && !a.hidden && a.active;
    let inside = on.then(|| b.allies_in_grid(i).into_iter().filter(|&j| j != i).collect());
    radian::encourage(b, i, "cetsyr:encourage", inside, &[grant]);
}

/// S3: every `interval` while the skill runs, the allies in range share out their HP.
fn skill_tick(b: &mut Battle, i: usize, _: &SkillContent) {
    let Some(c) = b.actors()[i].unit_config::<Bard>().copied() else {
        return;
    };
    let CetsyrSkill::Present { interval, .. } = c.skill else {
        return;
    };
    let state = b.actor_mut(i).content_mut().get_or_default::<Motes>();
    state.redistribute += DT;
    if state.redistribute + 1e-9 < interval {
        return;
    }
    state.redistribute -= interval;
    let pool = b.allies_in_grid(i);
    if pool.len() < 2 {
        return;
    }
    let (mut total, mut max) = (0., 0.);
    for &j in &pool {
        let a = b.actor_mut(j);
        a.effective_hp_ratio();
        total += a.hp();
        max += a.max_hp();
    }
    if max <= 0. {
        return;
    }
    let ratio = (total / max).min(1.);
    for j in pool {
        let a = b.actor_mut(j);
        a.set_current_hp((a.max_hp() * ratio).max(1.));
    }
}

fn attack_motes(b: &mut Battle, i: usize, c: Bard) {
    let CetsyrSkill::Future {
        count,
        speed,
        radius,
        damage,
        bind,
        ..
    } = c.skill
    else {
        return;
    };
    let a = &b.actors()[i];
    if !a.alive || a.hidden || !a.active {
        return;
    }
    let now = b.time();
    let Some(state) = a.content.get::<Motes>() else {
        return;
    };
    let elapsed = (now - state.launched).max(0.);
    // The orbit starts 1 tile out and widens by 0.01 per tick up to `radius`.
    let distance = (1. + 0.01 * (elapsed / DT).round()).min(radius);
    let center = a.position();
    for slot in 0..count {
        let Some(ready) = b.actors()[i].content.get::<Motes>()
            .and_then(|m| m.ready.get(slot)) else { break };
        if now + 1e-9 < *ready {
            continue;
        }
        // On both the inner and the outer orbit the angular speed is in radians per second (0.9).
        let angle = speed * elapsed + std::f64::consts::TAU * slot as f64 / count as f64;
        let Some(j) = orbit_contact(b, center, distance, angle, 0.4, false) else {
            continue;
        };
        b.actor_mut(i).content_mut().get_or_default::<Motes>().ready[slot] = now + c.cooldown;
        let mut event =
            DamageEvent::new(Some(i), DamageType::True, b.actors()[i].attack() * damage);
        event.is_skill = true;
        event.tags = vec!["skill", "mote"];
        b.deal_damage(j, event);
        if b.actors()[j].alive {
            b.status(i, j, Status::Bind, bind);
        }
    }
}

fn module_pulse(b: &mut Battle, i: usize, c: Bard) {
    let a = &b.actors()[i];
    if !a.alive || a.hidden {
        return;
    }
    let count = b
        .actors()
        .iter()
        .enumerate()
        .filter(|&(j, ally)| {
            j != i
                && ally.alive
                && !ally.hidden
                && ally.is_operator()
                && b.field_slot(j) == b.field_slot(i)
                && b.base_range_tiles_of(i).any(|t| t == ally.tile())
        })
        .count();
    if count >= c.module_count {
        b.actor_mut(i)
            .put(Buff::new("cetsyr:module", json!({"atkPct": c.module_atk})));
    } else {
        b.actor_mut(i).remove("cetsyr:module");
    }
}

fn install_cetsyr(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Bard>().unwrap();
    b.actor_mut(i).content_mut().insert(NoInspire);
    // The first heal comes 1 s after an ally enters the aura.
    crate::professions::install_bard(
        b,
        i,
        1.,
        move |a| if a.active { c.active_ratio } else { c.ratio },
    );
    b.actor_mut(i).content_mut().insert(Motes {
        ready: vec![f64::NEG_INFINITY; c.count],
        ..Motes::default()
    });
    if matches!(c.skill, CetsyrSkill::Future { .. }) {
        b.every_owned_effect(i, DT, false, move |b| {
            attack_motes(b, i, c);
            true
        });
    }
    let key = format!("cetsyr:mote:{}", i + 1);
    b.every_owned_effect(i, DT, false, move |b| {
        orbit(b, i, c, &key);
        true
    });
    b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| encourage(b, b.hook_owner().unwrap()));
    b.hooks_mut()
        .on_bard_regen
        .on_owned(i, 0, false, |b, i, j, v| {
            if b.hook_owner() == Some(i)
                && b.actors()[j]
                    .buffs
                    .iter()
                    .any(|f| f.key == format!("cetsyr:mote:{}", i + 1))
            {
                if let Some(c) = b.actors()[i].unit_config::<Bard>() {
                    *v *= c.mul;
                }
            }
        });
    b.hooks_mut()
        .on_damage_hit
        .on_owned(i, 0, false, |b, j, d| {
            let owner = &b.actors()[b.hook_owner().unwrap()];
            let Some(c) = owner.unit_config::<Bard>() else {
                return;
            };
            if !b.actors()[j].is_enemy()
                && b.actors()[j].field_seat() == owner.field_seat()
                && d.source
                    .and_then(|s| b.actors()[s].enemy_definition())
                    .is_some_and(|e| e.tags.iter().any(|t| t == "sarkaz"))
            {
                d.multiplier *= 1. - c.resist;
            }
        });
    if c.module_atk != 0. {
        b.every_owned_effect(i, 0.2, false, move |b| {
            module_pulse(b, i, c);
            true
        });
    }
    let h = b.hooks_mut();
    h.on_skill_open.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Bard>().copied() else {
            return;
        };
        let now = b.time();
        let state = b.actor_mut(i).content_mut().get_or_default::<Motes>();
        state.redistribute = 0.;
        if let CetsyrSkill::Future { count, .. } = c.skill {
            state.ready = vec![now; count];
            state.launched = now;
        }
    });
    h.on_skill_tick.on_owned(i, 0, false, |b, i, k| {
        if b.hook_owner() == Some(i) {
            skill_tick(b, i, k);
        }
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Bard>().copied() else {
            return;
        };
        if matches!(c.skill, CetsyrSkill::Future { .. }) {
            let state = b.actor_mut(i).content_mut().get_or_default::<Motes>();
            state.ready.sort_by(f64::total_cmp);
            state.ready.truncate(c.count);
        }
    });
}
