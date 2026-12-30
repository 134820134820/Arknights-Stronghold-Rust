use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Flag, HealOptions, SpGainOptions, SpSource};

const S1: &str = "skcom_def_up[3]";
const S2: &str = "skchr_mudrok_2";
const S3: &str = "skchr_mudrok_3";
const LAYERS: &str = "mudrok:layers";
const DORMANT: &str = "mudrok:dormant";
const AWAKE: &str = "mudrok:awake";
const SHELTERED: [Status; 3] = [Status::Stun, Status::Freeze, Status::Silence];
const MODULE: &str = "mudrok:module";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug)]
struct Mudrok {
    grid: Range,
    stun: f64,
    sleep: f64,
    slow: f64,
    awake: Value,
    skill_heal: f64,
    stun_chance: f64,
    max_layers: i32,
    new_layers: i32,
    interval: f64,
    shield_heal: f64,
    shield_sp: f64,
    sarkaz_scale: f64,
    non_sarkaz_damage: f64,
    blocked_scale: f64,
    lonely: Option<Value>,
}

#[derive(Default, Debug)]
struct Memory {
    layers: i32,
    asleep: Option<f64>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let range = grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| {
        (-1..=1)
            .flat_map(|r| (-1..=1).map(move |c| [r, c]))
            .collect()
    });
    match skill.id.as_str() {
        S1 => push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.)),
        S2 => {
            skill.kind = SkillKind::Instant;
            skill.range = Some(range.clone());
            skill.attack.enabled = true;
            skill.attack.all_in_range = true;
            skill.attack.can_hit_fly = Some(false);
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.9));
        }
        S3 => skill.attack.hit_all_blocked = Some(true),
        _ => return Err(format!("unknown Mudrock skill {}", skill.id)),
    }
    let atk = n(tb, "atk", 0.);
    let def = n(tb, "def", 0.);
    u.install_owned_hooks = Some(install_mudrok);
    u.kit_config = Some(std::sync::Arc::new(Mudrok {
        grid: range,
        stun: n(bb, "stun", if skill.id == S2 { 0.5 } else { 3. }),
        sleep: n(bb, "sleep", 10.),
        slow: (1. + n(bb, "move_speed", -0.6)).max(0.),
        awake: json!({"atkPct":n(bb, "atk", 0.),"defPct":n(bb, "def", 0.),
                     "batPct":n(bb, "base_attack_time", 0.)}),
        skill_heal: n(bb, "hp_ratio", 0.04),
        stun_chance: n(bb, "buff_prob", 0.3),
        max_layers: n(t0, "max_times", 3.) as i32,
        new_layers: n(t0, "times", 1.) as i32,
        interval: n(t0, "interval", 9.),
        shield_heal: n(t0, "hp_ratio", 0.2),
        shield_sp: n(t0, "sp", 0.),
        non_sarkaz_damage: n(t1, "damage_scale", 1.),
        sarkaz_scale: 1. - n(t1, "damage_resistance", 0.3),
        blocked_scale: n(tb, "damage_scale", 0.),
        lonely: (atk != 0. || def != 0.).then(|| json!({"atkPct":atk,"defPct":def})),
    }));
    Ok(())
}

fn set_layers(b: &mut Battle, i: usize, layers: i32) {
    let a = b.actor_mut(i);
    a.content_mut().get_or_default::<Memory>().layers = layers;
    if layers > 0 {
        let mut buff = Buff::new(LAYERS, Value::Null);
        buff.shield = layers;
        a.put(buff);
    } else {
        a.remove(LAYERS);
    }
}

/// Filling the last shield layer stops recharge. Losing it starts a fresh interval.
fn recharge(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let c = a.unit_config::<Mudrok>().unwrap();
    let (max, step, interval, deployment) =
        (c.max_layers, c.new_layers, c.interval, a.deployment());
    b.schedule_periodic(Cadence::delayed(interval), Some(i), move |b| {
        let a = &b.actors()[i];
        if a.deployment() != deployment || !a.alive {
            return false;
        }
        if a.hidden {
            return true;
        }
        let layers = (a.content.get::<Memory>().map_or(0, |s| s.layers) + step).min(max);
        set_layers(b, i, layers);
        layers < max
    });
}

fn heal_self(b: &mut Battle, i: usize, ratio: f64) {
    let hp = b.actor_mut(i).effective_max_hp();
    b.heal_with_options(i, i, hp * ratio, HealOptions::SELF);
}

fn targets_in_grid(b: &Battle, i: usize, grid: &[[i32; 2]]) -> Vec<usize> {
    b.side_units_in_grid(i, Some(grid), Some(true), 0, false)
        .into_iter()
        .filter(|&j| {
            let a = &b.actors()[j];
            !a.flag(Flag::Untargetable) && !a.flag(Flag::Sleep) && !a.stealthed()
        })
        .collect()
}

fn install_mudrok(b: &mut Battle, owner: usize) {
    let config = b.actors()[owner].unit_config::<Mudrok>().unwrap();
    let non_sarkaz = config.non_sarkaz_damage;
    let blocked_scale = config.blocked_scale;
    let lonely = config.lonely.clone();
    let h = b.hooks_mut();
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = b.actors()[i].unit_config::<Mudrok>().unwrap();
        let (max, step) = (c.max_layers, c.new_layers);
        set_layers(b, i, step.min(max));
        if step < max {
            recharge(b, i);
        }
    });
    h.on_damage_taken.to_unit(owner, 0, false, |b, i, _, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        let c = a.unit_config::<Mudrok>().unwrap();
        if !a.alive {
            return;
        }
        let left = a
            .buffs
            .iter()
            .find(|f| f.key == LAYERS)
            .map_or(0, |f| f.shield);
        let held = a.content.get::<Memory>().map_or(0, |s| s.layers);
        let broken = held - left;
        if broken > 0 {
            let (heal, sp, full) = (c.shield_heal, c.shield_sp, held == c.max_layers);
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Memory>()
                .layers = left;
            if full {
                recharge(b, i);
            }
            heal_self(b, i, heal * f64::from(broken));
            if sp > 0. {
                b.gain_skill_points(
                    i,
                    sp * f64::from(broken),
                    SpSource::Talent,
                    SpGainOptions::default(),
                );
            }
        }
    });
    h.on_damage_hit.to_unit(owner, 0, false, |b, i, hit| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if hit.source.is_some_and(|j| {
            b.actors()[j]
                .enemy_definition()
                .is_some_and(|e| e.tags.iter().any(|tag| tag == "sarkaz"))
        }) {
            hit.multiplier *= b.actors()[i].unit_config::<Mudrok>().unwrap().sarkaz_scale;
        }
    });
    if non_sarkaz != 1. {
        h.on_damage_output.from_unit(owner, 0, false, |b, i, j, hit, damage| {
            if matches!(hit.kind, DamageType::Phys | DamageType::Arts)
                && b.actors()[j].enemy_definition().is_some_and(|e| {
                    !e.tags.iter().any(|tag| tag == "sarkaz")
                })
            {
                *damage *= b.actors()[i].unit_config::<Mudrok>().unwrap().non_sarkaz_damage;
            }
        });
    }
    h.on_before_status.on_owned(owner, 0, false, |b, _, i, event| {
        if b.hook_owner() == Some(i)
            && b.actors()[i].buffs.iter().any(|f| f.key == DORMANT)
            && SHELTERED.contains(&event.status)
        {
            event.cancel = true;
        }
    });
    if blocked_scale > 0. {
        h.on_damage_hit.to_unit(owner, 0, false, |b, i, hit| {
            if b.hook_owner() == Some(i)
                && hit.source.is_some_and(|j| b.actors()[j].blocker == Some(i))
            {
                hit.multiplier *= b.actors()[i].unit_config::<Mudrok>().unwrap().blocked_scale;
            }
        });
    }
    if let Some(mods) = lonely {
        let i = owner;
        // The solo bonus applies while no ally stands on the eight neighbouring tiles.
        b.hold_aura_on(owner, Watch::ANYONE, move |b| {
            let a = &b.actors()[i];
            let (r, c) = a.tile();
            let alone = a.alive
                && !a.hidden
                && !b.actors().iter().enumerate().any(|(j, ally)| {
                    let (ar, ac) = ally.tile();
                    j != i
                        && ally.alive
                        && !ally.hidden
                        && ally.is_operator()
                        && (r - ar).abs() <= 1
                        && (c - ac).abs() <= 1
                });
            b.hold_own(i, MODULE, alone.then(|| mods.clone()));
        });
    }
}

pub(super) fn install(h: &mut Hooks) {
    // S3: everything in range is slowed while she sleeps
    h.install_unit.on(0, false, |b, i| {
        let a = &b.actors()[i];
        if a.unit_config::<Mudrok>().is_none() || a.skill_definition().is_none_or(|s| s.id != S3) {
            return;
        }
        b.hold_aura(i, move |b| {
            let a = &b.actors()[i];
            let c = a.unit_config::<Mudrok>().unwrap();
            let asleep =
                a.alive && a.active && a.content.get::<Memory>().is_some_and(|m| m.asleep.is_some());
            let area =
                if asleep { b.side_units_in_grid(i, Some(&c.grid), Some(true), 0, false) } else { Vec::new() };
            let (slow, key) = (c.slow, format!("mudrok:slow:{}", i + 1));
            let foes = b.aura_members(
                i,
                "mudrok:slow",
                |_, j| area.contains(&j),
                |b, j| !b.actors()[j].is_target_free(),
            );
            b.lease_on(&foes, &key, i, slow, || json!({"moveMul":slow}));
        });
    });
    h.on_skill_spell.on(0, false, |b, i, skill| {
        if skill.id == S2 && let Some(c) = b.actors()[i].unit_config::<Mudrok>() {
            heal_self(b, i, c.skill_heal);
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        let Some(c) = b.actors()[i].unit_config::<Mudrok>() else {
            return;
        };
        if skill.id == S3 {
            let mut buff = Buff::new(DORMANT, Value::Null);
            buff.left = c.sleep + 1.;
            buff.flags = json!({"invulnerable":true,"disarm":true,"noBlock":true});
            let a = b.actor_mut(i);
            a.content_mut().get_or_default::<Memory>().asleep = Some(0.);
            a.put(buff);
            for status in SHELTERED {
                a.remove(status.key());
            }
        }
    });
    h.on_attack_buffs.on(0, false, |b, i, j, impact| {
        let a = &b.actors()[i];
        if !impact.is_skill()
            || !b.actors()[j].alive
            || !a.skill_definition().is_some_and(|s| s.id == S2)
        {
            return;
        }
        if let Some(c) = a.unit_config::<Mudrok>() {
            let (chance, stun) = (c.stun_chance, c.stun);
            if chance > 0. && b.rng_draw() < chance {
                b.status(i, j, Status::Stun, stun);
            }
        }
    });
    h.on_skill_tick.on_kit::<Mudrok>(|b, i, s| {
        let dt = b.dt();
        if s.id != S3 {
            return;
        }
        let Some(t) = b.actors()[i].content.get::<Memory>().and_then(|m| m.asleep) else {
            return;
        };
        let Some(c) = b.actors()[i].unit_config::<Mudrok>() else {
            return;
        };
        let targets = targets_in_grid(b, i, &c.grid);
        let (stun, sleep, awake) = (c.stun, c.sleep, c.awake.clone());
        let elapsed = t + dt;
        let a = b.actor_mut(i);
        if elapsed + 1e-9 < sleep {
            a.content_mut().get_or_default::<Memory>().asleep = Some(elapsed);
            return;
        }
        a.content_mut().get_or_default::<Memory>().asleep = None;
        a.remove(DORMANT);
        for j in targets {
            if !b.actors()[j].is_flying() && b.actors()[j].alive {
                b.status(i, j, Status::Stun, stun);
            }
        }
        b.actor_mut(i).put(Buff::new(AWAKE, awake));
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Mudrok>().is_some() {
            let a = b.actor_mut(i);
            a.content_mut().get_or_default::<Memory>().asleep = None;
            a.remove(DORMANT);
            a.remove(AWAKE);
        }
    });
}
