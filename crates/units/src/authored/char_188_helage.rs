use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, HealOptions, hooks::Hooks};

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
struct Rose {
    deployment: u32,
    healed: bool,
}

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
    unit.kit_config = Some(std::sync::Arc::new(Helage {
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
    let on = cfg.protect > 0. && a.alive && !a.hidden && a.hp() / a.max_hp() < cfg.protect_hp;
    b.lease_protect([i], i, |_, _| on.then_some(cfg.protect));
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(1, false, |b, i, _| {
        if let Some(cfg) = b.actors()[i].unit_config::<Helage>().copied() {
            regen(b, i, cfg);
        }
    });
    h.on_battle_start.on(1, false, |b| {
        for i in b.initial_roster() {
            if let Some(cfg) = b.actors()[i].unit_config::<Helage>().copied() {
                regen(b, i, cfg);
            }
        }
    });
    h.install_unit.on(0, false, |b, i| {
        let Some(cfg) = b.actors()[i].unit_config::<Helage>().copied() else { return };
        recheck_on_deploy(b, i, BERSERK, 0.25, move |b, i| berserk(b, i, cfg));
        if cfg.protect > 0. {
            recheck_on_deploy(b, i, "helage:protect", 0.1, move |b, i| protect(b, i, cfg));
        }
        b.hooks_mut().on_tick.on_owned(i, 0, false, move |b, _| {
            let Some(i) = b.hook_owner() else { return };
            regen(b, i, cfg);
        });
    });
    h.on_fatal.on(fatal_order::TALENT, false, |b, i, _, _, outcome| {
        let a = b.actor_mut(i);
        let deployment = a.deployment();
        let rose = a.content.get::<Rose>().filter(|r| r.deployment == deployment).map(|r| r.healed);
        if !outcome.is_lethal() || rose == Some(true) {
            return;
        }
        let Some(rise) = a.unit_config::<Helage>().map(|cfg| cfg.rise).filter(|&rise| rise > 0.) else {
            return;
        };
        outcome.hold();
        if rose.is_none() {
            a.content_mut().insert(Rose { deployment, healed: false });
            b.after_effect(0.01, false, move |b| {
                let a = b.actor_mut(i);
                if a.deployment() == deployment {
                    a.content_mut().insert(Rose { deployment, healed: true });
                    let heal = a.max_hp() * rise;
                    let options = HealOptions {
                        ignore_heal_free: true,
                        ..HealOptions::SELF
                    };
                    b.heal_with_options(i, i, heal, options);
                }
            });
        }
    });
}
