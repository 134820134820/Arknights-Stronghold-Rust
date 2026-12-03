use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, hooks::Hooks};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_utage_1", "skchr_utage_2"];
const SERIOUS: &str = "utage:serious";

#[derive(Debug)]
struct Utage {
    speed: f64,
    floor: f64,
    loss: f64,
    resist: f64,
    resist_below: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let mut loss = 0.;
    if k.id == SKILLS[1] {
        k.timed_at_deployment(n(bb, "duration", 0.));
        attack_bonus(k, bb);
        loss = n(bb, "hp_ratio", 0.);
    } else {
        push_mod(&mut k.mods, "defPct", n(bb, "def", 0.));
        push_mod(
            &mut k.mods,
            "hpRegenRatio",
            n(bb, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        );
        push_mod(&mut k.mods, "blockCnt", -99.);
        k.attack.no_attack = true;
    }
    unit.kit_config = Some(Rc::new(Utage {
        speed: n(t, "min_attack_speed", 0.),
        floor: n(t, "min_hp_ratio", 0.),
        loss,
        resist: n(t, "damage_resistance", 0.),
        resist_below: n(t, "hp_ratio", 0.),
    }));
    unit.install_owned_hooks = Some(install_tick);
    Ok(())
}

fn protect(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    if let Some(c) = a.unit_config::<Utage>()
        && c.resist > 0.
        && a.alive
        && !a.hidden
        && a.hp_ratio() < c.resist_below
    {
        let resist = c.resist;
        b.apply_strongest(
            i,
            "protect",
            1.5 * DT,
            resist,
            json!({"physTakenMul":1. - resist,"artsTakenMul":1. - resist}),
            Some(i),
        );
    }
}

fn install_tick(b: &mut Battle, i: usize) {
    b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Utage>().filter(|_| a.alive && !a.hidden) else {
            return;
        };
        if c.speed > 0. && c.floor < 1. {
            let speed = c.speed * ((1. - a.hp_ratio()) / (1. - c.floor)).clamp(0., 1.);
            let old = a.buffs().iter().find(|buff| buff.key == SERIOUS);
            if !old.is_some_and(|f| (n(f.mods(), "aspd", 0.) - speed).abs() < 0.5) {
                if speed < 0.5 {
                    b.actor_mut(i).remove(SERIOUS);
                } else {
                    b.actor_mut(i)
                        .put(Buff::new(SERIOUS, json!({"aspd":speed})));
                }
            }
        }
        protect(b, i);
    });
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, skill| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Utage>() else {
            return;
        };
        if skill.id == SKILLS[0] {
            b.release_held(i);
        } else {
            let loss = a.hp() * c.loss;
            if loss > 0. && a.hp() - loss >= 1. {
                b.lose_hp(i, loss, Some(i), &[]);
            }
        }
    });
    h.on_damage_hit.on(0, false, |b, j, hit| {
        if let Some(i) = hit
            .source
            .filter(|_| hit.is_attack && hit.kind == DamageType::Phys)
            && b.actors()[j].is_enemy()
        {
            let a = &b.actors()[i];
            if a.active
                && a.unit_config::<Utage>().is_some()
                && a.unit_content()
                    .and_then(|c| c.skill.as_ref())
                    .is_some_and(|k| k.id == SKILLS[1])
            {
                hit.kind = DamageType::Arts;
            }
        }
        protect(b, j);
    });
}
