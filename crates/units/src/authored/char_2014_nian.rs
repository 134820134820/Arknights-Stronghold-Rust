use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DamageEvent, SpGainOptions, SpSource,
};

const S1: &str = "skchr_nian_1";
const S2: &str = "skchr_nian_2";
const S3: &str = "skchr_nian_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const ARMOR: &str = "talent:nian:armor";
const SHIELD: &str = "talent:nian:shield";
const BREAK: &str = "talent:nian:shieldBreak";
const GUARD: &str = "skill:nian:ironGuard";
const FORT: &str = "trait:nian:fortify";
const BLOCK: &str = "trait:nian:block";
const SEAL: &str = "nian:copperSeal";
// S3 aura: seconds between pulses, and the lifetime of the buff each pulse gives.

#[derive(Debug)]
struct Nian {
    shield: i32,
    break_mods: Value,
    break_cap: usize,
    break_sp: f64,
    block_def: f64,
    fort_hp: f64,
    fort_heal: f64,
    fort_heal_add: f64,
    fort_heal_max: f64,
    fort_cap: usize,
    counter: f64,
    silence: f64,
    guard_grid: Range,
    guard_mods: Value,
    guard_resist: f64,
}

#[derive(Debug, Default)]
struct Memory {
    layers: i32,
    fort_count: usize,
}

fn nonzero(values: &[(&str, f64)]) -> Value {
    Value::Object(
        values
            .iter()
            .filter(|(_, v)| *v != 0.)
            .map(|(key, v)| ((*key).into(), json!(v)))
            .collect(),
    )
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let armor = n(t0, "max_hp", 0.);
    let val = |key| n(bb, key, 0.);
    if armor > 0. {
        // Reserves this buff's place in the order, ahead of the static effects. It carries no stats yet, so
        // operators other than 重装 gain no HP from it.
        u.talents.push(Talent::RosterPermanent {
            key: ARMOR.into(),
            covers: |_, _, profession| profession == "TANK",
            sourced: false,
            at_least: 0,
            adds: false,
            mods: vec![("hpPct".into(), armor)],
        });
    }
    s.kind = SkillKind::Duration;
    match s.id.as_str() {
        S1 => {
            push_mod(&mut s.mods, "defPct", val("def"));
            push_mod(&mut s.mods, "atkPct", val("atk"));
            s.attack.enabled = true;
            s.attack.damage = Some(DamageType::Arts);
        }
        S2 => {
            push_mod(&mut s.mods, "defPct", val("def"));
            push_mod(&mut s.mods, "blockCnt", val("block_cnt"));
            s.attack.enabled = true;
            s.attack.no_attack = true;
        }
        S3 => {
            push_mod(&mut s.mods, "atkPct", val("nian_s_3[self].atk"));
            let block = val("nian_s_3[self].block_cnt");
            if block != 0. {
                push_mod(&mut s.mods, "blockCnt", block);
            }
        }
        _ => return Err(format!("unknown Nian skill {}", s.id)),
    }
    u.kit_config = Some(std::sync::Arc::new(Nian {
        shield: n(t1, "times", 0.) as i32,
        break_mods: nonzero(&[("atkPct", n(t1, "atk", 0.)), ("defPct", n(t1, "def", 0.))]),
        break_cap: (n(t1, "max_stack_cnt", 1.) as usize).max(1),
        break_sp: n(t1, "sp", 0.),
        block_def: n(tb, "def", 0.),
        fort_hp: n(tb, "max_hp", 0.),
        fort_heal: n(tb, "heal_scale", 1.),
        fort_heal_add: n(tb, "heal_scale_addition", 0.),
        fort_heal_max: n(tb, "heal_scale_max_value", f64::INFINITY),
        fort_cap: n(tb, "max_stack_cnt", 0.) as usize,
        counter: val("atk_scale"),
        silence: val("silence"),
        guard_grid: grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| {
            // Default guard area: a five-by-five grid without its four corners.
            (-2_i32..=2)
                .rev()
                .flat_map(|r| {
                    (-2_i32..=2)
                        .filter(move |c| r.abs() != 2 || c.abs() != 2)
                        .map(move |c| [r, c])
                })
                .collect()
        }),
        guard_mods: nonzero(&[
            ("defPct", val("nian_s_3[ally].def")),
            ("blockCnt", val("nian_s_3[ally].block_cnt")),
        ]),
        guard_resist: (-val("one_minus_status_resistance")).clamp(0., 0.95),
    }));
    Ok(())
}

fn is_tank(a: &simcore_engine::engine::Actor) -> bool {
    a.is_operator() && a.profession() == Some("TANK")
}

fn refresh_block(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Nian>() else {
        return;
    };
    let want = c.block_def != 0. && a.alive && a.is_blocking();
    let has = a.buffs().iter().any(|f| f.key == BLOCK);
    if want && !has {
        let mods = json!({"defPct":c.block_def});
        b.actor_mut(i).put(Buff::new(BLOCK, mods));
    } else if !want && has {
        b.actor_mut(i).remove(BLOCK);
    }
}

fn refresh_fort(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Nian>() else {
        return;
    };
    if c.fort_cap == 0 || (c.fort_hp <= 0. && c.fort_heal_add <= 0.) {
        return;
    }
    let count = if a.alive {
        // Counts the 重装 on the field, herself included. Devices and isolated allies do not count.
        b.actors()
            .iter()
            .enumerate()
            .filter(|&(j, ally)| {
                ally.alive
                    && !ally.is_enemy()
                    && !ally.is_device()
                    && (i == j || !ally.is_isolated())
                    && is_tank(ally)
            })
            .count()
            .min(c.fort_cap)
    } else {
        0
    };
    // A same-tick revival clears the buff before the next pulse.
    let last_count = a
        .buffs()
        .iter()
        .find(|f| f.key == FORT)
        .and_then(|_| a.content().get::<Memory>())
        .map_or(0, |m| m.fort_count);
    if last_count == count {
        return;
    }
    let count = if last_count < count { last_count + 1 } else { last_count - 1 };
    let n = count as f64;
    let mods = nonzero(&[
        ("hpPct", c.fort_hp * n),
        (
            "healingTakenMul",
            (c.fort_heal + c.fort_heal_add * n).min(c.fort_heal_max),
        ),
    ]);
    let a = b.actor_mut(i);
    a.content_mut().get_or_default::<Memory>().fort_count = count;
    if count > 0 {
        a.put(Buff::new(FORT, mods));
    } else {
        a.remove(FORT);
    }
}

fn shield_break(b: &mut Battle, i: usize, shield: &Buff, _: &DamageEvent, _: f64, _: bool) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Nian>() else {
        return;
    };
    if a.content().get::<Memory>().map_or(0, |m| m.layers) <= shield.shield {
        return;
    }
    let mods = c.break_mods.clone();
    let (cap, sp) = (c.break_cap, c.break_sp);
    let a = b.actor_mut(i);
    a.content_mut().get_or_default::<Memory>().layers = shield.shield;
    if mods.as_object().is_some_and(|m| !m.is_empty()) {
        let buff = match a.buffs().iter().find(|f| f.key == BREAK).cloned() {
            Some(mut buff) => {
                buff.stacks = (buff.stacks + 1).min(cap);
                buff
            }
            None => Buff::new(BREAK, mods),
        };
        a.put(buff);
    }
    if sp > 0. {
        b.gain_skill_points(i, sp, SpSource::Talent, SpGainOptions::default());
    }
    // The observer reads this layer immediately after native shield absorption.
    if shield.shield == 0 {
        b.actor_mut(i).remove_by_seq(shield.seq);
    }
}

fn copper_seal(b: &mut Battle, i: usize, _: &Buff, d: &DamageEvent, _: f64, _: bool) {
    let Some(j) = d.source else { return };
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Nian>() else {
        return;
    };
    if !a.alive || !b.actors()[j].is_enemy() || !b.actors()[j].alive {
        return;
    }
    let (amount, silence) = (a.attack() * c.counter, c.silence);
    if amount > 0. {
        let mut hit = DamageEvent::classified(
            Some(i), DamageType::Arts, amount,
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.ignore_select = true;
        hit.tags = vec!["skill", "counter"];
        b.deal_damage(j, hit);
    }
    if silence > 0. && b.actors()[j].alive {
        b.status(i, j, Status::Silence, silence);
    }
}

fn iron_guard(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let c = a.unit_config::<Nian>().unwrap();
    let on = a.alive && a.active && a.skill_definition().is_some_and(|s| s.id == S3);
    let area = if on { b.side_units_in_grid(i, Some(&c.guard_grid), Some(false), 0, true) } else { Vec::new() };
    let mods = c.guard_mods.clone();
    let strength = n(&mods, "defPct", 0.);
    let resist = c.guard_resist;
    let allies =
        b.aura_allies(i, GUARD, on, |b, j| i != j && b.actors()[j].is_operator() && area.contains(&j));
    b.lease_on(&allies, GUARD, i, strength, || mods.clone());
    if resist > 0. {
        b.lease_status_on(&allies, Status::Resist, i, resist);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Nian>().is_none() {
            return;
        }
        if b.actors()[i].unit_config::<Nian>().unwrap().fort_cap > 0 {
            recheck_on_deploy(b, i, FORT, 0.2, refresh_fort);
        }
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            if let Some(i) = b.hook_owner() {
                refresh_block(b, i);
            }
        });
    });
    h.on_deploy.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Nian>() else {
            return;
        };
        if c.shield > 0 {
            let mut shield = Buff::new(SHIELD, Value::Null);
            shield.shield = c.shield;
            if c.break_sp != 0. || c.break_mods.as_object().is_some_and(|m| !m.is_empty()) {
                shield.injury.observe = Some(shield_break);
            }
            let a = b.actor_mut(i);
            a.content_mut().get_or_default::<Memory>().layers = shield.shield;
            a.put(shield);
        }
        refresh_block(b, i);
    });
    h.on_battle_start.on(0, false, |b| {
        for i in b.initial_roster() {
            refresh_block(b, i);
        }
    });
    h.on_skill_open.on(0, false, |b, i, s| match s.id.as_str() {
        S2 => {
            let mut buff = Buff::new(SEAL, Value::Null);
            buff.injury.observe = Some(copper_seal);
            b.actor_mut(i).put(buff);
        }
        S3 => iron_guard(b, i),
        _ => {}
    });
    h.install_unit.on(0, false, |b, i| {
        let a = &b.actors()[i];
        if a.unit_config::<Nian>().is_some() && a.skill_definition().is_some_and(|s| s.id == S3) {
            b.hold_aura_on(i, Watch::ANYONE, move |b| iron_guard(b, i));
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let Some(s) = b.actors()[i].skill_definition() else {
            return;
        };
        match s.id.as_str() {
            S2 => b.actor_mut(i).remove(SEAL),
            S3 => iron_guard(b, i),
            _ => {}
        }
    });
}
