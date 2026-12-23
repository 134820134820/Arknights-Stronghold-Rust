use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, StatusEvent};
use std::rc::Rc;

const S1: &str = "skchr_zumama_1";
const S2: &str = "skchr_zumama_2";
const S3: &str = "skchr_zumama_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const VALOR: &str = "talent:zumama:valor";

#[derive(Debug)]
struct Duelist {
    threshold: f64,
    attack_scale: f64,
    protect: f64,
    block_sp: f64,
    free_sp_ratio: Option<f64>,
    block_atk: f64,
    block_def: f64,
    self_stun: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    attack_bonus(skill, bb);
    if skill.id != S2 {
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.0));
    }
    match skill.id.as_str() {
        S1 => skill.kind = SkillKind::Passive,
        S2 => bat_layered(
            &d["skill"],
            &mut skill.mods,
            bat_mod(n(bb, "base_attack_time", 0.0), unit.stats.bat, false),
        ),
        S3 => {
            push_mod(&mut skill.mods, "blockCnt", n(bb, "block_cnt", 0.0));
            push_mod(
                &mut skill.mods,
                "hpRegenRatio",
                n(bb, "hp_recovery_per_sec_by_max_hp_ratio", 0.0),
            );
        }
        _ => unreachable!(),
    }
    let valor = &d["namedTalents"][0]["bb"];
    let tb = &d["traitBb"];
    unit.kit_config = Some(Rc::new(Duelist {
        threshold: n(valor, "hp_ratio", 0.5),
        attack_scale: n(valor, "atk_scale", 1.0),
        protect: n(valor, "damage_resistance", 0.0),
        // The RA-A talent upgrade is restricted to Reclamation Algorithm.
        block_sp: if d["loadout"]["moduleId"] == "uniequip_004_zumama" {
            0.2
        } else {
            n(&d["namedTalents"][1]["bb"], "sp_recovery_per_sec", 0.0)
        },
        free_sp_ratio: num(&tb["sp_recover_ratio"]),
        block_atk: n(tb, "atk", 0.0),
        block_def: n(tb, "def", 0.0),
        self_stun: if skill.id == S3 {
            n(bb, "stun", 0.0)
        } else {
            0.0
        },
    }));
    unit.install_owned_hooks = Some(install_duelist);
    Ok(())
}

fn valor(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let c = a.unit_config::<Duelist>().unwrap();
    let (up, high, scale, dr) = (
        a.alive,
        a.alive && a.hp_ratio() > c.threshold + 1e-9,
        c.attack_scale,
        c.protect,
    );
    let has = a.buffs().iter().any(|buff| buff.key == VALOR);
    if high && !has && scale != 1.0 {
        b.actor_mut(i)
            .put(Buff::new(VALOR, json!({"atkScaleMul": scale})));
    } else if !high && has {
        b.actor_mut(i).remove(VALOR);
    }
    if up && !high && dr > 0.0 {
        b.apply_strongest(
            i,
            "protect",
            0.1 + 0.05,
            dr,
            json!({"physTakenMul": 1.0 - dr, "artsTakenMul": 1.0 - dr}),
            Some(i),
        );
    }
}

fn toggle(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Duelist>() else {
        return;
    };
    let (sp, ratio, atk, def) = (c.block_sp, c.free_sp_ratio, c.block_atk, c.block_def);
    let blocking = a.alive && a.is_blocking();
    let free = a.alive && !a.is_blocking();
    let a = b.actor_mut(i);
    for (key, wanted) in [
        ("talent:zumama:fight", blocking && sp > 0.0),
        ("trait:zumama:duel", free),
        ("trait:zumama:block", blocking && (atk != 0.0 || def != 0.0)),
    ] {
        let has = a.buffs().iter().any(|buff| buff.key == key);
        if wanted && !has {
            let mut buff = Buff::new(
                key,
                match key {
                    "talent:zumama:fight" => json!({"spRecoveryFlat": sp}),
                    "trait:zumama:duel" => ratio
                        .map(|r| json!({"spRecoveryMul": (1.0 + r).max(0.0)}))
                        .unwrap_or(Value::Null),
                    _ => json!({"atkPct": atk, "defPct": def}),
                },
            );
            if key == "trait:zumama:duel" && ratio.is_none() {
                buff.flags = json!({"noSp": true});
            }
            a.put(buff);
        } else if !wanted && has {
            a.remove(key);
        }
    }
}

fn install_duelist(b: &mut Battle, i: usize) {
    b.every_owned_effect(i, 0.1, true, move |b| {
        valor(b, i);
        true
    });
    let h = b.hooks_mut();
    h.on_deploy.on_owned(i, 0, false, |b, deployed, _| {
        if b.hook_owner() == Some(deployed) {
            valor(b, deployed);
            toggle(b, deployed);
        }
    });
    h.on_tick
        .on_owned(i, 0, false, |b, _| toggle(b, b.hook_owner().unwrap()));
    h.on_battle_start
        .on_owned(i, 0, false, |b| toggle(b, b.hook_owner().unwrap()));
    // During the S3 transformation she is immune to stun, freeze and silence.
    h.on_before_status.on_owned(i, 0, false, |b, _, j, event| {
        let a = &b.actors()[j];
        if b.hook_owner() == Some(j) && a.active && a.spell_pending()
            && a.skill_definition().is_some_and(|k| k.id == S3)
            && matches!(event.status, Status::Stun | Status::Freeze | Status::Silence)
        {
            event.cancel = true;
        }
    });
    h.on_skill_tick.on_owned(i, 0, false, |b, i, skill| {
        if b.hook_owner() == Some(i) && skill.id == S2 {
            for enemy in b.actors()[i].blocked_enemies().to_vec() {
                if b.actors()[enemy].blocker == Some(i) {
                    let mut status = StatusEvent::new(Status::Stun, 0.1);
                    status.resist_applied = true;
                    b.apply_status(Some(i), enemy, status);
                }
            }
        }
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        if let Some(c) = a.unit_config::<Duelist>().filter(|_| a.alive) {
            if c.self_stun > 0.0 {
                b.status(i, i, Status::Stun, c.self_stun);
            }
        }
    });
}
