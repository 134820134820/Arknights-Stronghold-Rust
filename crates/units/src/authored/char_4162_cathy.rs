use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_cathy_1", "skchr_cathy_2"];

#[derive(Debug)]
struct Forge {
    attack: f64,
    defense: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    unit.board_token = Some(crawler::configure);
    let bb = &d["skill"]["bb"];
    if skill.id == SKILLS[0] {
        unit.install_owned_hooks = Some(install_forge);
        skill.kind = SkillKind::Passive;
        let attack = n(bb, "s1_atk", 0.);
        let defense = n(bb, "s1_def", 0.);
        push_mod(&mut skill.mods, "atkPct", attack);
        push_mod(&mut skill.mods, "defPct", defense);
        unit.kit_config = Some(Rc::new(Forge { attack, defense }));
    } else {
        unit.kit_config = Some(Rc::new(crawler::Overclock(num(&bb["overwrite_ratio"]))));
        unit.install_owned_hooks = Some(withdraw_tokens_on_exit);
        skill.kind = SkillKind::Duration;
        skill.attack.enabled = true;
        skill.attack.no_attack = true;
        push_mod(&mut skill.mods, "hpPct", n(bb, "max_hp", 0.));
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
    }
    Ok(())
}

pub(super) fn install(hooks: &mut Hooks) {
    crawler::install(hooks);
}

fn install_forge(battle: &mut Battle, owner: usize) {
    withdraw_tokens_on_exit(battle, owner);
    battle
        .hooks_mut()
        .on_skill_open
        .on_owned(owner, 0, false, |battle, i, _| {
            if battle.hook_owner() != Some(i) {
                return;
            }
            let actor = &battle.actors()[i];
            let Some(forge) = actor.unit_config::<Forge>() else {
                return;
            };
            let generation = actor.deployment();
            let mods = json!({"atkPct":forge.attack,"defPct":forge.defense});
            let key = format!("cathy:forge:{}", i + 1);
            battle.every_owned_effect(i, 0.2, false, move |battle| {
                let actor = &battle.actors()[i];
                if actor.deployment() != generation {
                    return false;
                }
                if actor.is_alive() {
                    let seat = actor.field_seat();
                    for (j, ally) in battle.actors_mut().iter_mut().enumerate() {
                        if j != i
                            && ally.field_seat() == seat
                            && ally.is_alive()
                            && !ally.is_enemy()
                            && !ally.is_summon()
                            && !ally.is_device()
                            && ally.buffs().iter().any(|buff| buff.key == "cathy:shield")
                        {
                            let mut buff = Buff::new(&key, mods.clone());
                            buff.left = 0.25;
                            ally.put(buff);
                        }
                    }
                }
                true
            });
        });
}

#[path = "cathy_crawler.rs"]
mod crawler;
