use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DT, DamageEvent, Flag, SpGainOptions, SpSource, StatusEvent,
};
use std::rc::Rc;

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
const AURA: f64 = 0.2;
const AURA_DUR: f64 = 0.25;

#[derive(Debug)]
struct Nian {
    armor: f64,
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
    guard_elapsed: f64,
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
            characters: &[],
            sourced: false,
            mods: Vec::new(),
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
    u.kit_config = Some(Rc::new(Nian {
        armor,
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
        let mut hit = DamageEvent::new(Some(i), DamageType::Arts, amount);
        hit.can_dodge = false;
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
    let Some(c) = b.actors()[i].unit_config::<Nian>() else {
        return;
    };
    let allies = b.side_units_in_grid(i, Some(&c.guard_grid), Some(false), 0, true);
    let mods = c.guard_mods.clone();
    let strength = n(&mods, "defPct", 0.);
    let resist = c.guard_resist;
    for j in allies {
        let a = &b.actors()[j];
        if i == j || !a.is_operator() || a.flag(Flag::Isolated) {
            continue;
        }
        if !a.buffs().iter().any(|f| {
            f.key == GUARD
                && f.source != Some(i)
                && n(f.mods(), "defPct", 0.) > strength
                && f.left > 0.05
        }) {
            let mut buff = Buff::new(GUARD, mods.clone());
            buff.left = AURA_DUR;
            buff.source = Some(i);
            b.actor_mut(j).put(buff);
        }
        if resist > 0. {
            let mut event = StatusEvent::new(Status::Resist, AURA_DUR);
            event.value = Some(resist);
            b.apply_status(Some(i), j, event);
        }
    }
}

// Fill the ARMOR slots the roster placeholder put on every operator of a seat: Tanks get the
// value of the last Nian that wrote it, the others lose the empty slot.
fn fill_armor(b: &mut Battle, armor: &[(Option<usize>, f64)]) {
    for ally in b.actors_mut() {
        let Some((_, hp)) = armor
            .iter()
            .rev()
            .find(|(seat, _)| *seat == ally.field_seat())
        else {
            continue;
        };
        let Some(seq) = ally.buffs().iter().find(|f| f.key == ARMOR).map(|f| f.seq) else {
            continue;
        };
        if is_tank(ally) {
            let mut buff = Buff::new(ARMOR, json!({"hpPct":hp}));
            buff.seq = seq;
            buff.persist = true;
            ally.put(buff);
        } else {
            ally.remove_by_seq(seq);
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_roster_setup.on(0, false, |b| {
        let armor = b
            .actors()
            .iter()
            .filter_map(|a| {
                let c = a.unit_config::<Nian>()?;
                (c.armor > 0.).then_some((a.field_seat(), c.armor))
            })
            .collect::<Vec<_>>();
        fill_armor(b, &armor);
    });
    // Apply the talent when an operator enters
    // mid-battle as a bench summon or hand replacement,
    // as well as during initial roster setup.
    h.install_unit.on(0, false, |b, i| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Nian>() else {
            return;
        };
        if i >= b.operator_count() && c.armor > 0. {
            let armor = [(a.field_seat(), c.armor)];
            fill_armor(b, &armor);
        }
        // Her block count and the bonus from the number of 重装 are updated every tick.
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            if let Some(i) = b.hook_owner() {
                refresh_block(b, i);
                refresh_fort(b, i);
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
        for i in 0..b.operator_count() {
            refresh_block(b, i);
        }
    });
    h.on_skill_open.on(0, false, |b, i, s| match s.id.as_str() {
        S2 => {
            let mut buff = Buff::new(SEAL, Value::Null);
            buff.injury.observe = Some(copper_seal);
            b.actor_mut(i).put(buff);
        }
        S3 => {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Memory>()
                .guard_elapsed = 0.;
            iron_guard(b, i);
        }
        _ => {}
    });
    h.on_skill_tick.on(0, false, |b, i, s| {
        if s.id == S3 {
            let mem = b.actor_mut(i).content_mut().get_or_default::<Memory>();
            mem.guard_elapsed += DT;
            if mem.guard_elapsed + 1e-9 >= AURA {
                mem.guard_elapsed -= AURA;
                iron_guard(b, i);
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let Some(s) = b.actors()[i].skill_definition() else {
            return;
        };
        match s.id.as_str() {
            S2 => b.actor_mut(i).remove(SEAL),
            S3 => {
                for a in b.actors_mut() {
                    if let Some(f) = a
                        .buffs()
                        .iter()
                        .find(|f| f.key == GUARD && f.source == Some(i))
                    {
                        a.remove_by_seq(f.seq);
                    }
                }
            }
            _ => {}
        }
    });
}
