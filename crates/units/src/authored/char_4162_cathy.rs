use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};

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
    let forge = battle.actors()[owner].unit_config::<Forge>().unwrap();
    let (attack, defense) = (forge.attack, forge.defense);
    battle.hold_aura_on(owner, Watch::ANYONE, move |battle| {
        let host = &battle.actors()[owner];
        let (on, seat) = (host.is_alive(), host.field_seat());
        let all = 0..battle.actors().len();
        // two 凯瑟琳 forge an ally once
        battle.lease_strongest(
            all,
            "cathy:forge",
            owner,
            attack,
            |b, j| {
                let ally = &b.actors()[j];
                on && j != owner
                    && ally.field_seat() == seat
                    && ally.is_alive()
                    && !ally.is_enemy()
                    && !ally.is_summon()
                    && !ally.is_device()
                    && ally.buffs().iter().any(|buff| buff.key == "cathy:shield")
            },
            |_, _| json!({"atkPct":attack,"defPct":defense}),
        );
    });
}

#[path = "cathy_crawler.rs"]
mod crawler;
