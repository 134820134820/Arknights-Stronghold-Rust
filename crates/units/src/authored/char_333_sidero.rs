use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, StatusEvent};

pub(super) const SKILLS: &[&str] = &["skcom_heal_self[3]", "skchr_sidero_2"];

#[derive(Debug)]
struct Sidero {
    kills_needed: f64,
    aspd: f64,
    resistance: f64,
    fragile: f64,
    heal_ratio: f64,
}

#[derive(Debug, Default)]
struct Kills(u32);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let heal_ratio = if skill.id == SKILLS[0] {
        skill.kind = SkillKind::Instant;
        n(bb, "heal_scale", 0.)
    } else {
        skill.kind = SkillKind::Duration;
        skill.range = grid(&raw["rangeGrid"]);
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        push_mod(
            &mut skill.mods,
            "hpRegenRatio",
            n(bb, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        );
        0.
    };
    unit.install_owned_hooks = Some(install_sidero);
    unit.kit_config = Some(std::sync::Arc::new(Sidero {
        kills_needed: n(t, "times", 0.),
        aspd: n(t, "attack_speed", 0.),
        resistance: (-n(t, "one_minus_status_resistance", 0.)).clamp(0., 0.95),
        fragile: n(&d["traitBb"], "damage_scale", 1.) - 1.,
        heal_ratio,
    }));
    Ok(())
}

fn install_sidero(battle: &mut Battle, owner: usize) {
    let cfg = battle.actors()[owner].unit_config::<Sidero>().unwrap();
    let (fragile, kills_needed, heal_ratio) = (cfg.fragile, cfg.kills_needed, cfg.heal_ratio);
    let hooks = battle.hooks_mut();
    hooks.on_deploy.on_owned(owner, 0, false, |battle, i, _| {
        if battle.hook_owner() == Some(i) {
            let actor = battle.actor_mut(i);
            actor.content_mut().get_or_default::<Kills>().0 = 0;
            actor.remove("sidero:kills");
        }
    });
    if kills_needed > 0. {
        hooks
            .on_kill_victim
            .on_owned(owner, 0, false, |battle, killer, victim| {
                let i = battle.hook_owner().unwrap();
                if killer != Some(i) {
                    return;
                }
                let actor = &battle.actors()[i];
                let Some(cfg) = actor.unit_config::<Sidero>() else {
                    return;
                };
                if !actor.is_alive()
                    || !battle.actors()[victim].is_enemy()
                    || cfg.kills_needed <= 0.
                {
                    return;
                }
                let (needed, aspd, resistance) = (cfg.kills_needed, cfg.aspd, cfg.resistance);
                let actor = battle.actor_mut(i);
                let count = &mut actor.content_mut().get_or_default::<Kills>().0;
                if *count as f64 >= needed {
                    return;
                }
                *count += 1;
                if (*count as f64) < needed {
                    return;
                }
                if aspd != 0. {
                    actor.put(Buff::new("sidero:kills", json!({"aspd":aspd})));
                }
                if resistance > 0. {
                    let mut status = StatusEvent::new(Status::Resist, f64::INFINITY);
                    status.value = Some(resistance);
                    battle.apply_status(Some(i), i, status);
                }
            });
    }
    if heal_ratio > 0. {
        hooks
            .on_skill_open
            .on_owned(owner, 0, false, |battle, i, _| {
                if battle.hook_owner() != Some(i) {
                    return;
                }
                let actor = &battle.actors()[i];
                if let Some(cfg) = actor.unit_config::<Sidero>() {
                    if cfg.heal_ratio > 0. {
                        battle.heal(i, i, actor.max_hp() * cfg.heal_ratio, false);
                    }
                }
            });
    }
    if fragile > 0. {
        battle.hold_blockee_status(owner, Status::ArtsFragile, fragile);
    }
}
