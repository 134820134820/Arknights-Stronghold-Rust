use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use std::collections::BTreeSet;

pub(super) const SKILLS: &[&str] = &["skchr_cathy_1", "skchr_cathy_2"];

#[derive(Debug)]
struct Forge {
    attack: f64,
    defense: f64,
}

const FORGED: &str = "cathy:forge";

/// Check each recipient once per shield grant.
#[derive(Debug, Default)]
struct Met(BTreeSet<(usize, u32)>);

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
        unit.kit_config = Some(std::sync::Arc::new(Forge { attack, defense }));
    } else {
        unit.kit_config = Some(std::sync::Arc::new(crawler::Overclock(num(&bb["overwrite_ratio"]))));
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
    // an ally carrying a shield of the skill is reinforced for as long as it lasts
    battle.hold_aura_on(owner, Watch::ANYONE, move |battle| {
        let host = &battle.actors()[owner];
        let (on, seat) = (host.is_alive(), host.field_seat());
        let forge = host.unit_config::<Forge>().unwrap();
        let mods = json!({"atkPct":forge.attack,"defPct":forge.defense});
        let bearers: BTreeSet<_> = (0..battle.actors().len())
            .filter(|&j| {
                let ally = &battle.actors()[j];
                on && ally.field_seat() == seat
                    && ally.is_alive()
                    && !ally.is_enemy()
                    && !ally.is_summon()
                    && !ally.is_device()
                    && ally.buffs().iter().any(|buff| buff.key == "cathy:shield")
            })
            .map(|j| (j, battle.actors()[j].deployment()))
            .collect();
        let met = battle.actor_mut(owner).content_mut().get_or_default::<Met>();
        let before = std::mem::replace(&mut met.0, bearers.clone());
        for &(j, _) in before.difference(&bearers) {
            let given = battle.actors()[j].buffs().iter().find(|b| b.key == FORGED && b.source == Some(owner));
            if let Some(seq) = given.map(|b| b.seq) {
                battle.actor_mut(j).remove_by_seq(seq);
            }
        }
        for &(j, _) in bearers.difference(&before) {
            let ally = &battle.actors()[j];
            if ally.unit_config::<Forge>().is_none() && !ally.buffs().iter().any(|b| b.key == FORGED) {
                let mut buff = Buff::new(FORGED, mods.clone());
                buff.source = Some(owner);
                battle.actor_mut(j).put(buff);
            }
        }
    });
}

#[path = "cathy_crawler.rs"]
mod crawler;
