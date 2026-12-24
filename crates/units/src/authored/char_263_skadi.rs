use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};

pub(super) const SKILLS: &[&str] = &["skcom_quickattack[3]", "skchr_skadi_2", "skchr_skadi_3"];

pub(super) const ABYSSAL: &[&str] = &[
    "char_263_skadi",
    "char_143_ghost",
    "char_218_cuttle",
    "char_474_glady",
    "char_1023_ghost2",
    "char_4145_ulpia",
];

#[derive(Clone, Copy, Debug)]
struct Skadi {
    tide: Option<(f64, f64)>,
}

#[derive(Debug)]
struct TideUsed(u32);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let talents = &d["namedTalents"];
    match skill.id.as_str() {
        "skchr_skadi_2" => {
            skill.timed_at_deployment(n(bb, "duration", 20.0));
            attack_bonus(skill, bb);
        }
        "skchr_skadi_3" => {
            attack_bonus(skill, bb);
            push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.0));
            push_mod(&mut skill.mods, "hpPct", n(bb, "max_hp", 0.0));
        }
        _ => {
            for (key, attr) in [
                ("atk", "atkPct"),
                ("def", "defPct"),
                ("max_hp", "hpPct"),
                ("attack_speed", "aspd"),
            ] {
                let value = n(bb, key, 0.0);
                if value != 0.0 {
                    push_mod(&mut skill.mods, attr, value);
                }
            }
        }
    }
    unit.stats.respawn_time =
        (unit.stats.respawn_time + n(&talents[1]["bb"], "respawn_time", 0.0)).max(0.0);
    if let Some(scale) = num(&tb["atk_scale"]).filter(|&scale| scale > 0.0) {
        unit.profile.blocked_scale = scale;
    }
    let tide = if !tb["value"].is_null() || !tb["hp_ratio"].is_null() {
        if n(tb, "hp_ratio", 1.0) != 1.0 {
            return Err("skadi tide module requires full-HP revival".into());
        }
        let hp = num(&tb["value"]).map_or_else(|| n(tb, "max_hp", 0.4), |v| 1.0 - v);
        Some((hp.max(0.05), n(tb, "attack_speed", 0.0)))
    } else {
        None
    };
    unit.talents.push(Talent::RosterPermanent {
        key: "talent:skadi_predator".into(),
        mods: vec![("atkPct".into(), n(&talents[0]["bb"], "atk", 0.0))],
        covers: |id, _| ABYSSAL.contains(&id),
        sourced: true,
    });
    if tide.is_some() {
        unit.install_owned_hooks = Some(install_tide);
    }
    unit.kit_config = Some(std::sync::Arc::new(Skadi { tide }));
    Ok(())
}

fn install_tide(battle: &mut Battle, unit: usize) {
    battle
        .hooks_mut()
        .on_fatal
        .on_owned(unit, -50, false, |battle, unit, _, _, prevented| {
            if battle.hook_owner() != Some(unit) || *prevented {
                return;
            }
            let actor = battle.actor_mut(unit);
            let Some((hp, aspd)) = actor.unit_config::<Skadi>().and_then(|config| config.tide)
            else {
                return;
            };
            let deployment = actor.deployment();
            if actor
                .content
                .get::<TideUsed>()
                .is_some_and(|used| used.0 == deployment)
            {
                return;
            }
            actor.content_mut().insert(TideUsed(deployment));
            actor.put(Buff::new(
                "trait:skadi_tide",
                json!({"hpMul": hp, "aspd": aspd}),
            ));
            actor.set_full();
            *prevented = true;
        });
}
