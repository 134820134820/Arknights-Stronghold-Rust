use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, hooks::Hooks};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_helage_1", "skchr_helage_2", "skchr_helage_3"];

const BERSERK: &str = "talent:helage:berserk";
const REGEN: &str = "talent:helage:regen";
const LOW_REGEN: &str = "talent:helage:regenLow";

#[derive(Clone, Copy, Debug)]
struct Helage {
    max_aspd: f64,
    min_hp: f64,
    regen: f64,
    low_hp: f64,
    low_regen: f64,
    protect_hp: f64,
    protect: f64,
    rise: f64,
}

#[derive(Debug)]
struct Rose(u32);

#[derive(Debug)]
struct BerserkValue(f64);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let t2 = &d["namedTalents"][2]["bb"];
    let tb = &d["traitBb"];
    if skill.id == SKILLS[0] {
        skill.kind = instant_kind(skill.charges);
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        skill.attack.hits = Some(2);
    } else {
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        if skill.id == SKILLS[1] {
            push_mod(&mut skill.mods, "dodgePhys", n(bb, "prob", 0.));
            skill.attack.enabled = true;
            skill.attack.hits = Some(2);
        } else {
            skill.range_extend = Some(n(bb, "ability_range_forward_extend", 0.) as i32);
            skill.max_targets = Some(n(bb, "attack@max_target", 1.).max(1.) as usize);
        }
    }
    unit.kit_config = Some(Rc::new(Helage {
        max_aspd: n(t0, "min_attack_speed", 0.),
        min_hp: n(t0, "min_hp_ratio", 0.),
        regen: n(t1, "hp_recovery_per_sec", 0.),
        low_hp: n(t2, "hp_ratio", 0.),
        low_regen: n(t2, "hp_recovery_per_sec", 0.),
        protect_hp: n(t0, "hp_ratio", 0.),
        protect: n(t0, "damage_resistance", 0.),
        rise: n(tb, "hp_ratio", 0.),
    }));
    Ok(())
}

fn regen(b: &mut Battle, i: usize, cfg: Helage) {
    let a = b.actor_mut(i);
    let up = a.alive && !a.hidden;
    let blocking = a.is_blocking();
    let low = a.hp() / a.max_hp() < cfg.low_hp;
    for (key, want, amount) in [
        (REGEN, !blocking, cfg.regen),
        (LOW_REGEN, blocking && low, cfg.low_regen),
    ] {
        match (
            up && want && amount > 0.,
            a.buffs.iter().any(|x| x.key == key),
        ) {
            (true, false) => a.put(Buff::new(key, json!({"hpRegen": amount}))),
            (false, true) => a.remove(key),
            _ => {}
        }
    }
}

fn berserk(b: &mut Battle, i: usize, cfg: Helage) {
    if cfg.max_aspd <= 0. || cfg.min_hp >= 1. {
        return;
    }
    let a = b.actor_mut(i);
    let v = cfg.max_aspd * ((1. - a.hp() / a.max_hp()) / (1. - cfg.min_hp)).clamp(0., 1.);
    if !a.alive || a.hidden {
        a.remove(BERSERK);
        return;
    }
    if a.content
        .get::<BerserkValue>()
        .is_some_and(|last| (last.0 - v).abs() < 0.05)
        && a.buffs.iter().any(|x| x.key == BERSERK)
    {
        return;
    }
    if v < 0.05 {
        a.remove(BERSERK);
    } else {
        a.content_mut().insert(BerserkValue(v));
        a.put(Buff::new(BERSERK, json!({"aspd": v})));
    }
}

fn protect(b: &mut Battle, i: usize, cfg: Helage) {
    let a = &b.actors()[i];
    if cfg.protect > 0. && a.alive && !a.hidden && a.hp() / a.max_hp() < cfg.protect_hp {
        let taken = 1. - cfg.protect;
        b.apply_strongest(
            i,
            "protect",
            0.05,
            cfg.protect,
            json!({"physTakenMul": taken, "artsTakenMul": taken}),
            Some(i),
        );
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(1, false, |b, i, _| {
        if let Some(cfg) = b.actors()[i].unit_config::<Helage>().copied() {
            regen(b, i, cfg);
        }
    });
    h.on_battle_start.on(1, false, |b| {
        for i in 0..b.operator_count() {
            if let Some(cfg) = b.actors()[i].unit_config::<Helage>().copied() {
                regen(b, i, cfg);
            }
        }
    });
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Helage>().is_none() {
            return;
        }
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            let Some(i) = b.hook_owner() else { return };
            let Some(cfg) = b.actors()[i].unit_config::<Helage>().copied() else {
                return;
            };
            berserk(b, i, cfg);
            regen(b, i, cfg);
            protect(b, i, cfg);
        });
    });
    h.on_damage_hit.on(0, false, |b, i, _| {
        if let Some(cfg) = b.actors()[i].unit_config::<Helage>().copied() {
            protect(b, i, cfg);
        }
    });
    h.on_fatal.on(-50, false, |b, i, _, _, prevented| {
        let a = b.actor_mut(i);
        if *prevented
            || a.content
                .get::<Rose>()
                .is_some_and(|r| r.0 == a.deployment())
        {
            return;
        }
        if let Some(cfg) = a
            .unit_config::<Helage>()
            .copied()
            .filter(|cfg| cfg.rise > 0.)
        {
            let deployment = a.deployment();
            a.content_mut().insert(Rose(deployment));
            *prevented = true;
            a.set_current_hp((a.max_hp() * cfg.rise).max(1.));
        }
    });
}
