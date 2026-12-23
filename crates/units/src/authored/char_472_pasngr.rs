use super::*;
use simcore_engine::engine::{Battle, Buff, DT, DamageEvent, hooks::Hooks};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_pasngr_1", "skchr_pasngr_2", "skchr_pasngr_3"];
const S3: &str = "skchr_pasngr_3";
const N4: [[i32; 2]; 5] = [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]];
const ROWS: i32 = simcore_engine::engine::stage::ROWS;
const COLS: i32 = simcore_engine::engine::stage::COLS;

/// The exact key, else the first key ending with `.key` or `]key`.
fn bv(bb: &Value, key: &str, default: f64) -> f64 {
    if let Some(v) = bb[key].as_f64() {
        return v;
    }
    bb.as_object()
        .and_then(|o| {
            o.iter()
                .find(|(k, v)| {
                    (k.ends_with(&format!(".{key}")) || k.ends_with(&format!("]{key}")))
                        && v.as_f64().is_some()
                })
                .and_then(|(_, v)| v.as_f64())
        })
        .unwrap_or(default)
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let profile = unit.profile.chain.ok_or("pasngr chain profile")?;
    match skill.id.as_str() {
        // S1 电能之触: the next attack bounces over max_target with its own 停顿
        "skchr_pasngr_1" => {
            skill.kind = SkillKind::Instant;
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(bv(bb, "atk_scale", 1.0));
            skill.attack.chain = Some(Chain {
                count: bv(bb, "max_target", 4.0).floor().max(1.0) as usize,
                falloff: num(&tb["skill@pasngr_s_1.chain.atk_scale"])
                    .map(|v| 1.0 - v)
                    .unwrap_or(profile.falloff),
                sluggish: bv(bb, "sluggish", 0.5),
            });
        }
        // S2 聚焦指令: base attack time ×(1 + v) (akdata 乘算负数), range +1, bounces attack@max_target
        "skchr_pasngr_2" => {
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.0));
            let bat = n(bb, "base_attack_time", 0.0);
            if bat != 0.0 {
                bat_layered(&d["skill"], &mut skill.mods, bat.max(-0.9));
            }
            let extend = n(bb, "ability_range_forward_extend", 0.0);
            if extend != 0.0 {
                skill.range_extend = Some(extend as i32);
            }
            skill.attack.enabled = true;
            skill.attack.chain = Some(Chain {
                count: n(bb, "attack@max_target", 5.0).floor().max(1.0) as usize,
                ..profile
            });
        }
        // S3 centers a four-second storm on the highest-HP enemy in skill range.
        // The storm stays on that spot. After one interval, and every interval thereafter,
        // choose a random enemy in the surrounding box. Lightning chains within 1.7 tiles up to
        // chain.max_target and slows each enemy hit. Damage uses the attacker's ATK at cast time.
        _ => {
            let mut raw = d.clone();
            raw["skillText"]["genericRuntime"] = Value::Bool(false);
            *skill = generic_skill(&raw)?.ok_or("pasngr S3")?;
            skill.kind = instant_kind(skill.charges);
            // An official trigger rule in the data stays; any other falls back to the default.
            if skill.rule != SkillTrigger::Official {
                skill.rule = SkillTrigger::Default;
            }
            skill.attack.enabled = false;
            let area = grid(&d["skill"]["rangeGrid"]);
            skill.trigger_range = area.or_else(|| skill.range.clone());
        }
    }
    let storm = (skill.id == S3).then(|| Storm {
        area: grid(&d["skill"]["rangeGrid"]).unwrap_or_default(),
        scale: n(bb, "atk_scale", 1.0),
        duration: n(bb, "duration", 4.0),
        interval: n(bb, "interval", 0.5).max(DT),
        count: n(bb, "chain.max_target", 4.0).floor().max(1.0) as usize,
        hop: num(&tb["skill@chain.atk_scale"]).unwrap_or(1.0 - profile.falloff),
        sluggish: n(bb, "sluggish", 0.0),
    });
    let t0 = &d["talents"][0]["bb"];
    let t1 = &d["talents"][1]["bb"];
    unit.install_owned_hooks = Some(install_owned);
    unit.kit_config = Some(Rc::new(Config {
        storm,
        threshold: n(t0, "hp_ratio", 0.8),
        enhance: bv(t0, "damage_scale", 1.0),
        enhance_for: bv(t0, "duration", 3.0),
        lone_atk: n(t1, "atk", 0.0),
        lone_sp: n(t1, "sp_recovery_per_sec", 0.0),
    }));
    Ok(())
}

#[derive(Clone, Debug)]
struct Storm {
    area: Vec<[i32; 2]>,
    scale: f64,
    duration: f64,
    interval: f64,
    count: usize,
    hop: f64,
    sluggish: f64,
}

#[derive(Clone, Copy, Debug)]
struct Cloud {
    centre: (i32, i32),
    atk: f64,
    elapsed: f64,
    next: f64,
    until: f64,
}

#[derive(Debug, Default)]
struct Clouds(Vec<Cloud>);

#[derive(Clone, Debug)]
struct Config {
    storm: Option<Storm>,
    threshold: f64,
    enhance: f64,
    enhance_for: f64,
    lone_atk: f64,
    lone_sp: f64,
}

fn up(battle: &Battle, i: usize) -> bool {
    let a = &battle.actors()[i];
    a.alive && !a.hidden
}

fn keys_around(r: i32, c: i32, offsets: &[[i32; 2]]) -> Vec<u16> {
    offsets
        .iter()
        .map(|&[dr, dc]| (r + dr, c + dc))
        .filter(|&(rr, cc)| (0..ROWS).contains(&rr) && (0..COLS).contains(&cc))
        .map(|(rr, cc)| (rr * COLS + cc) as u16)
        .collect()
}

// The storm requires an eligible enemy
// for its centre. Every strike and
// chain hop also skips invisible and
// otherwise untargetable enemies.
fn foe(b: &Battle, t: usize) -> bool {
    targetable_foe(&b.actors()[t])
}

// Choose the highest-HP enemy in skill range, breaking ties by earlier index. The target is taken at the
// start of the cast; the storm forms where it stands when the cast fires.
fn open_storm(b: &mut Battle, i: usize) {
    let Some(st) = b.actors()[i]
        .unit_config::<Config>()
        .and_then(|c| c.storm.clone())
    else {
        return;
    };
    let mut best: Option<(usize, f64)> = None;
    for t in b.side_units_in_grid(i, Some(&st.area), Some(true), 0, false) {
        let hp = b.actors()[t].hp();
        if foe(b, t) && best.is_none_or(|(_, h)| hp > h) {
            best = Some((t, hp));
        }
    }
    b.set_spell_targets(i, best.map(|(t, _)| t).into_iter().collect());
}

fn spell_storm(b: &mut Battle, i: usize) {
    let Some(st) = b.actors()[i]
        .unit_config::<Config>()
        .and_then(|c| c.storm.clone())
    else {
        return;
    };
    let Some(t) = b.spell_targets(i).first().copied().filter(|&t| b.actors()[t].alive) else {
        return;
    };
    let cloud = Cloud {
        centre: b.actors()[t].tile(),
        atk: b.actors()[i].attack(),
        elapsed: 0.,
        next: st.interval,
        until: st.duration,
    };
    b.actor_mut(i)
        .content_mut()
        .get_or_default::<Clouds>()
        .0
        .push(cloud);
}

fn strike(b: &mut Battle, i: usize, st: &Storm, cloud: Cloud) {
    let (r, c) = cloud.centre;
    let inside: Vec<usize> = (0..b.actors().len())
        .filter(|&t| {
            let (tr, tc) = b.actors()[t].tile();
            foe(b, t) && (tr - r).abs() + (tc - c).abs() <= 2
        })
        .collect();
    if inside.is_empty() {
        return;
    }
    // Draw one random target when the lightning strikes.
    let pick = ((b.rng_draw() * inside.len() as f64) as usize).min(inside.len() - 1);
    let mut visited = vec![inside[pick]];
    let mut amount = cloud.atk * st.scale;
    loop {
        let t = *visited.last().unwrap();
        let mut hit = DamageEvent::new(Some(i), DamageType::Arts, amount);
        hit.is_attack = true;
        hit.is_skill = true;
        hit.tags = vec!["skill", "storm"];
        b.deal_damage(t, hit);
        if st.sluggish > 0. && b.actors()[t].alive {
            b.status(i, t, Status::Sluggish, st.sluggish);
        }
        if visited.len() >= st.count {
            break;
        }
        let (x, y) = b.actors()[t].position();
        let mut next: Option<(usize, f64)> = None;
        for u in 0..b.actors().len() {
            if visited.contains(&u) || !foe(b, u) {
                continue;
            }
            let (ux, uy) = b.actors()[u].position();
            let d = ((ux - x).powi(2) + (uy - y).powi(2)).sqrt();
            if d <= 1.7 && next.is_none_or(|(_, e)| d < e - 1e-9) {
                next = Some((u, d));
            }
        }
        let Some((u, _)) = next else { break };
        visited.push(u);
        amount *= st.hop;
    }
}

fn storm_tick(b: &mut Battle, i: usize) {
    let Some(st) = b.actors()[i]
        .unit_config::<Config>()
        .and_then(|c| c.storm.clone())
    else {
        return;
    };
    let clouds = b
        .actor_mut(i)
        .content_mut()
        .get_mut::<Clouds>()
        .map(|c| std::mem::take(&mut c.0))
        .unwrap_or_default();
    let mut kept = Vec::new();
    for mut cloud in clouds {
        cloud.elapsed += DT;
        if cloud.elapsed + 1e-9 >= cloud.next && cloud.next <= cloud.until + 1e-9 {
            cloud.next += st.interval;
            // The storm ends when its caster leaves.
            if up(b, i) {
                strike(b, i, &st, cloud);
            }
        }
        if cloud.next <= cloud.until + 1e-9 && up(b, i) {
            kept.push(cloud);
        }
    }
    let state = b.actor_mut(i).content_mut().get_or_default::<Clouds>();
    kept.append(&mut state.0);
    state.0 = kept;
}

// 机理分析: an attack on a target at or above hp_ratio marks it; marked targets take ×damage_scale.
fn enhance(battle: &mut Battle, target: usize, d: &mut DamageEvent) {
    let i = battle.hook_owner().unwrap();
    if d.source != Some(i) {
        return;
    }
    let Some(c) = battle.actors()[i].unit_config::<Config>() else {
        return;
    };
    let (thr, ds, dur) = (c.threshold, c.enhance, c.enhance_for);
    if !battle.actors()[target].is_enemy() || d.kind == DamageType::Element {
        return;
    }
    let key = format!("pasngr:enhance:{}", i + 1);
    if d.is_attack && battle.actors()[target].hp_ratio() >= thr - 1e-9 {
        let mut b = Buff::new(&key, Value::Null);
        b.left = dur;
        b.source = Some(i);
        battle.actor_mut(target).put(b);
    }
    if battle.actors()[target].buffs.iter().any(|b| b.key == key) {
        d.multiplier *= ds;
    }
}

// 孤卒: every 0.25 s, no enemy body on the 4 surrounding tiles ⇒ a 0.4 s ATK / SP buff.
fn lone(battle: &mut Battle, i: usize) {
    if !up(battle, i) {
        return;
    }
    let (atk, sp) = {
        let c = battle.actors()[i].unit_config::<Config>().unwrap();
        (c.lone_atk, c.lone_sp)
    };
    let (r, c) = battle.actors()[i].tile();
    let near = keys_around(r, c, &N4);
    let crowded = (0..battle.actors().len()).any(|j| {
        let e = &battle.actors()[j];
        e.is_enemy() && e.alive && !e.hidden && battle.body_in_keys(j, &near)
    });
    if crowded {
        return;
    }
    let mut b = Buff::new(
        "pasngr:lone",
        serde_json::json!({"atkPct": atk, "spRecoveryFlat": sp}),
    );
    b.left = 0.4;
    battle.actor_mut(i).put(b);
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Config>().is_some() {
            b.every_owned_effect(i, 0.25, false, move |b| {
                lone(b, i);
                true
            });
        }
    });
}

fn install_owned(b: &mut Battle, owner: usize) {
    let storm = b.actors()[owner]
        .unit_config::<Config>()
        .is_some_and(|c| c.storm.is_some());
    let h = b.hooks_mut();
    h.on_damage_hit.on_owned(owner, 0, false, enhance);
    if storm {
        h.on_skill_open.on_owned(owner, 0, false, |b, i, k| {
            if k.id == S3 && b.hook_owner() == Some(i) {
                open_storm(b, i);
            }
        });
        h.on_skill_spell.on_owned(owner, 0, false, |b, i, k| {
            if k.id == S3 && b.hook_owner() == Some(i) {
                spell_storm(b, i);
            }
        });
        h.on_tick.on_owned(owner, 0, false, |b, _| {
            if let Some(i) = b.hook_owner() {
                storm_tick(b, i);
            }
        });
    }
}
