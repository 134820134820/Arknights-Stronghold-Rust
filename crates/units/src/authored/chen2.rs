use simcore_engine::engine::{Cadence, Schedule};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, stage::COLS};
use simcore_engine::math::powi;
use std::collections::BTreeSet;
pub(super) const SKILLS: &[&str] = &["skchr_chen2_1", "skchr_chen2_2", "skchr_chen2_3"];
const HOLIDAY: &str = "talent:chen2:holiday";
// Slime left by S2 and S3: pulse interval and effect duration, in seconds.

#[derive(Debug, Clone, Copy)]
enum Shot {
    HighPressure,
    Charge { ammo: usize },
    Storm,
}

#[derive(Debug, Clone, Copy)]
struct Slime {
    life: f64,
    movement: f64,
    defense: f64,
}

#[derive(Debug)]
struct SlimeField {
    owner: usize,
    keys: Vec<u16>,
    next: Schedule,
    until: f64,
}
#[derive(Debug, Default)]
struct SlimeFields(Vec<SlimeField>);
const SLIME_INTERVAL: f64 = 0.2;
const SLIME_TIME: f64 = 0.25;

#[derive(Debug, Default)]
struct Water(bool);

#[derive(Debug)]
struct WaterOwner(bool);
#[derive(Debug)]
struct Chen {
    self_spare: f64,
    sniper_spare: f64,
    other_spare: f64,
    shot: Shot,
    slime: Option<Slime>,
    holiday: Mods,
    holiday_water: Mods,
    sets_water: bool,
    front: Option<Range>,
    front_scale: f64,
}
#[derive(Debug)]
struct Spared {
    tick: u32,
    attack: u32,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let bb = &d["skill"]["bb"];
    u.profile.all_in_range = true;
    u.profile.front_scale = None;
    k.kind = SkillKind::Ammo;
    k.ends_with_last_round = k.id == "skchr_chen2_1";
    k.attack.enabled = true;
    attack_bonus(k, bb);
    let (shot, rounds) = match k.id.as_str() {
        "skchr_chen2_2" => (
            Shot::Charge {
                ammo: n(bb, "attack@another_trigger_time", 0.).max(1.) as usize,
            },
            8.,
        ),
        "skchr_chen2_3" => {
            k.range = grid(&d["skill"]["rangeGrid"]);
            k.attack.hits = Some(2);
            (Shot::Storm, 32.)
        }
        _ => (Shot::HighPressure, 4.),
    };
    k.ammo = n(bb, "attack@trigger_time", rounds).max(1.) as usize;
    let slime = (!matches!(shot, Shot::HighPressure)).then(|| Slime {
        life: n(bb, "attack@projectile_life_time", 5.),
        movement: n(bb, "attack@move_speed", 0.),
        defense: n(bb, "attack@def", 0.),
    });
    let base = n(t, "spareshot_chen.prob", 0.);
    let (holiday, holiday_water, sets_water) = holiday_lines(t1);
    if !holiday.is_empty() {
        u.talents.push(Talent::Permanent {
            key: HOLIDAY.into(),
            mods: holiday.clone(),
        });
    }
    u.kit_config = Some(std::sync::Arc::new(Chen {
        self_spare: n(t, "e_spareshot_chen.prob", base),
        sniper_spare: n(t, "chen2_t_002[spareshot][sniper].prob", n(t, "prob", 0.)),
        other_spare: n(t, "chen2_t_002[spareshot][other].prob", 0.),
        shot,
        slime,
        holiday,
        holiday_water,
        sets_water,
        front: grid(&d["traitRange"]),
        front_scale: n(&d["traitBb"], "atk_scale", 1.5),
    }));
    Ok(())
}
fn front(b: &Battle, i: usize, j: usize, c: &Chen) -> bool {
    if let Some(grid) = &c.front {
        return b.inside_range(i, j, grid);
    }
    let a = &b.actors()[i];
    let t = &b.actors()[j];
    let (r, col) = a.tile();
    let (fr, fc) = match a.dir.as_str() {
        "LEFT" => (0, -1),
        "UP" => (1, 0),
        "DOWN" => (-1, 0),
        _ => (0, 1),
    };
    if let Some(shape) = t.enemy_shape() {
        return shape.keys(t.x, t.y, 19, 21).any(|key| {
            let (dr, dc) = (i32::from(key) / 21 - r, i32::from(key) % 21 - col);
            dr * fc - dc * fr == 0 && dr * fr + dc * fc >= 0
        });
    }
    let (tr, tc) = t.tile();
    (tr - r) * fc - (tc - col) * fr == 0 && (t.x - a.x) * fc as f64 + (t.y - a.y) * fr as f64 >= 0.
}
fn holiday_lines(bb: &Value) -> (Mods, Mods, bool) {
    let common_atk = n(bb, "chen2_t_2[common].atk", 0.);
    let common_aspd = n(bb, "chen2_t_2[common].attack_speed", 0.);
    let map_atk = n(bb, "chen2_t_2[map].atk", 0.);
    let map_aspd = n(bb, "chen2_t_2[map].attack_speed", 0.);
    // Only the stage-3 RPR-Y talent has map ATK, and it sets the water tag.
    let sets_water = map_atk != 0.;
    let (water_atk, water_aspd) = if sets_water {
        (
            map_atk,
            if map_aspd != 0. {
                map_aspd
            } else {
                common_aspd
            },
        )
    } else {
        (common_atk + map_atk, common_aspd + map_aspd)
    };
    let mut common = Vec::new();
    if common_atk != 0. {
        common.push(("atkPct".into(), common_atk));
    }
    if common_aspd != 0. {
        common.push(("aspd".into(), common_aspd));
    }
    let mut water = Vec::new();
    if water_atk != 0. {
        water.push(("atkPct".into(), water_atk));
    }
    if water_aspd != 0. {
        water.push(("aspd".into(), water_aspd));
    }
    (common, water, sets_water)
}

fn apply_holiday(b: &mut Battle, i: usize) {
    let actor = &b.actors()[i];
    let Some(c) = actor.unit_config::<Chen>() else {
        return;
    };
    let water = b.content().get::<Water>().is_some_and(|w| w.0);
    let line = if water { &c.holiday_water } else { &c.holiday };
    let mods = Value::Object(
        line.iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect(),
    );
    if actor
        .buffs()
        .iter()
        .any(|buff| buff.key == HOLIDAY && *buff.mods() == mods)
    {
        return;
    }
    if line.is_empty() {
        b.actor_mut(i).remove(HOLIDAY);
    } else {
        let mut buff = Buff::new(HOLIDAY, mods);
        buff.persist = true;
        b.actor_mut(i).put(buff);
    }
}

fn clear_water(b: &mut Battle, i: usize) {
    if let Some(owner) = b.actor_mut(i).content_mut().get_mut::<WaterOwner>()
        && owner.0
    {
        owner.0 = false;
        b.content_mut().get_or_default::<Water>().0 = false;
        apply_holiday(b, i);
    }
}

fn spare_chance(b: &Battle, i: usize) -> f64 {
    let a = &b.actors()[i];
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, src)| src.alive && !src.hidden)
        .filter_map(|(j, src)| {
            let c = src.unit_config::<Chen>()?;
            Some(if i == j {
                c.self_spare
            } else if a.is_operator() && a.profession() == Some("SNIPER") {
                c.sniper_spare
            } else if a.is_operator()
                && a.unit_content()?.deployment_position == Some(DeploymentPosition::Ranged)
            {
                c.other_spare
            } else {
                0.
            })
        })
        .fold(0., f64::max)
        .min(1.)
}

fn def_factor(actor: &simcore_engine::engine::Actor, key: &str) -> f64 {
    let (mut pct, mut mul) = (0., 1.);
    for buff in actor.buffs().iter().filter(|buff| buff.key != key) {
        pct += n(buff.mods(), "defPct", 0.) * buff.stacks as f64;
        mul *= powi(n(buff.mods(), "defMul", 1.), buff.stacks as i32);
    }
    (1. + pct).max(0.) * mul
}

/// Every hit of a slime slows the ground enemies on it and lowers their DEF; the slime outlives its source.
fn slime_hits(b: &mut Battle) {
    let mut fields = std::mem::take(b.content_mut().get_or_default::<SlimeFields>());
    let now = b.time();
    fields.0.retain(|f| f.until > now + 1e-9);
    let mut hits = BTreeSet::new();
    for f in &mut fields.0 {
        if !f.next.due(now) {
            continue;
        }
        hits.extend(b.actors().iter().enumerate().filter_map(|(j, enemy)| {
            (enemy.is_enemy()
                && enemy.alive
                && !enemy.hidden
                && !enemy.is_flying()
                && enemy.body_tiles().any(|(r, c)| f.keys.contains(&((r * COLS + c) as u16))))
            .then_some((f.owner, j))
        }));
    }
    b.content_mut().insert(fields);
    for (i, j) in hits {
        let Some(slime) = b.actors()[i].unit_config::<Chen>().and_then(|c| c.slime) else {
            continue;
        };
        let key = format!("chen2:slime#{}", i + 1);
        let factor = def_factor(&b.actors()[j], &key);
        let defense = if factor > 1e-6 { slime.defense / factor } else { slime.defense };
        let mut buff = Buff::new(&key, json!({"moveMul": (1. + slime.movement).max(0.), "defFlat": defense}));
        buff.source = Some(i);
        buff.left = SLIME_TIME;
        b.actor_mut(j).put(buff);
    }
}

fn leave_slime(b: &mut Battle, i: usize, slime: Slime) {
    if slime.life <= 0. || (slime.movement == 0. && slime.defense == 0.) {
        return;
    }
    // One ownerless hook for every source's slime, from the first shot on.
    if b.content().get::<SlimeFields>().is_none() {
        b.hooks_mut().on_tick.on(0, false, |b, _| slime_hits(b));
    }
    let now = b.time();
    let keys = b.actors()[i].range_keys().to_vec();
    let field = SlimeField { owner: i, keys, next: Cadence::immediate(SLIME_INTERVAL).starting(now), until: now + slime.life };
    b.content_mut().get_or_default::<SlimeFields>().0.push(field);
}

pub(super) fn install(h: &mut Hooks) {
    h.on_damage_calculate.from_kit::<Chen>(0, false, |b, j, d| {
        let Some(i) = d.source else {
            return;
        };
        let Some(c) = b.actors()[i].unit_config::<Chen>() else {
            return;
        };
        if b.actors()[j].is_enemy() && (b.initial_roster()).any(|k| {
            let a = &b.actors()[k];
            let Some(other) = a.unit_config::<Chen>() else { return false };
            a.is_alive() && !a.is_hidden() && (front(b, k, j, other)
                || (a.ammo_skill_running() && !matches!(other.shot, Shot::Charge { .. })
                    && b.in_garrison_range(k, j, false)))
        }) {
            d.amount *= c.front_scale;
        }
    });
    h.on_attack.on(-50, false, |b, i, _, _, _| {
        let a = &b.actors()[i];
        if !a.ammo_skill_running() {
            return;
        }
        if !a
            .skill_definition()
            .is_some_and(|skill| skill.uses_cartridges)
        {
            return;
        }
        let p = spare_chance(b, i);
        if p > 0. && b.rng_draw() < p {
            let tick = b.tick;
            let a = b.actor_mut(i);
            let attack = a.attack_count();
            a.content_mut().insert(Spared { tick, attack });
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        let actor = &b.actors()[i];
        let Some(Shot::Charge { ammo }) = actor.unit_config::<Chen>().map(|c| c.shot) else {
            return;
        };
        let extra = if actor.charged_cast() {
            ammo.saturating_sub(actor.skill_rounds())
        } else {
            0
        };
        b.actor_mut(i).add_ammo(extra);
    });
    h.on_skill_attack_performed.on(0, false, |b, i, _| {
        let actor = &b.actors()[i];
        let Some(c) = actor.unit_config::<Chen>() else {
            return;
        };
        let extra = matches!(c.shot, Shot::Storm) && actor.skill_rounds() > 1;
        if let Some(slime) = c.slime {
            leave_slime(b, i, slime);
        }
        // S3's extra round is spent and announced after the spare roll, before normal ammo consumption.
        if extra && let Some(skill) = b.actors()[i].unit_content().and_then(|u| u.skill.clone()) {
            b.spend_skill_ammo(i, 1, Some(&skill));
        }
    });
    h.on_skill_start.on(0, false, |b, i, _| {
        if b.actors()[i]
            .unit_config::<Chen>()
            .is_some_and(|c| c.sets_water)
        {
            b.actor_mut(i).content_mut().insert(WaterOwner(true));
            b.content_mut().get_or_default::<Water>().0 = true;
            apply_holiday(b, i);
        }
    });
    h.on_skill_end.on(0, false, |b, i, _| clear_water(b, i));
    h.on_death.on(0, false, clear_water);
    // 假日余韵 is refreshed every tick once there has been water on the field.
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Chen>().is_some() {
            b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
                if let Some(i) = b.hook_owner()
                    && b.content().get::<Water>().is_some()
                {
                    apply_holiday(b, i);
                }
            });
        }
    });
    h.on_ammo_used.on(100, false, |b, i, _, _| {
        let a = &b.actors()[i];
        if a.ammo_skill_running()
            && a.content
                .get::<Spared>()
                .is_some_and(|s| s.tick == b.tick && s.attack == a.attack_count())
        {
            b.actor_mut(i).add_ammo(1);
        }
    });
}
