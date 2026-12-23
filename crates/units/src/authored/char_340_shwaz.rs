use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, StatusEvent};
use std::rc::Rc;

const S1: &str = "skchr_shwaz_1";
const S2: &str = "skchr_shwaz_2";
const S3: &str = "skchr_shwaz_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const CROSSFIRE: &str = "talent:shwaz:crossfire";
const AURA_EVERY: f64 = 0.5; // seconds between aura refreshes

#[derive(Debug)]
struct Schwarz {
    scale: f64,
    cut: f64,
    duration: f64,
    normal_chance: f64,
    skill_chance: f64,
    front: f64,
    crossfire: f64,
    squad: bool,
}

#[derive(Debug)]
struct PierceRoll {
    volley: Option<u32>,
    proc: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    data: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &data["skill"]["bb"];
    let t0 = &data["namedTalents"][0]["bb"];
    let t1 = &data["namedTalents"][1]["bb"];
    if skill.id == S1 {
        skill.kind = SkillKind::Instant;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        skill.attack.enabled = true;
    } else {
        attack_bonus(skill, bb);
        if skill.id == S2 {
            skill.attack.enabled = true;
        } else {
            skill.range = Some(
                grid(&data["skill"]["rangeGrid"])
                    .unwrap_or_else(|| (0..4).map(|col| [0, col]).collect()),
            );
            push_mod(
                &mut skill.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false),
            );
        }
    }
    let front = n(&data["traitBb"], "atk_scale", 1.);
    let mut scale = n(t0, "atk_scale", 1.);
    if front != 1. && scale == front {
        // ARC-Y stage 1 merges its hidden 105% into talent 0. Use backups.json's named 160%.
        scale = 1.6;
    }
    let crossfire = n(t1, "atk", 0.);
    // Only ARC-X stage 3 raises the field talent above 10% and switches it to the squad.
    let squad = crossfire > 0.1;
    if squad {
        // Reserves the squad buff's place in the order on every roster operator. `squad_crossfire` later fills in
        // the snipers' and drops the rest.
        unit.talents.push(Talent::RosterPermanent {
            key: CROSSFIRE.into(),
            mods: Vec::new(),
            characters: &[],
            sourced: true,
        });
    }
    let normal_chance = n(t0, "prob", 0.);
    unit.kit_config = Some(Rc::new(Schwarz {
        scale,
        cut: -n(t0, "def", 0.),
        duration: n(t0, "defdown_duration", 5.),
        normal_chance,
        skill_chance: n(bb, "talent@prob", normal_chance),
        front,
        crossfire,
        squad,
    }));
    Ok(())
}

fn hit(battle: &mut Battle, target: usize, damage: &mut DamageEvent) {
    let Some(source) = damage.source.filter(|_| {
        damage.is_attack && damage.kind != DamageType::Element && battle.actors()[target].is_enemy()
    }) else {
        return;
    };
    let Some(config) = battle.actors()[source].unit_config::<Schwarz>() else {
        return;
    };
    let (scale, front) = (config.scale, config.front);
    if !damage.off_target {
        let chance = if damage.is_skill {
            config.skill_chance
        } else {
            config.normal_chance
        };
        let previous = battle.actors()[source]
            .content()
            .get::<PierceRoll>()
            .filter(|roll| damage.source_attack.is_some() && roll.volley == damage.source_attack);
        let proc = if let Some(previous) = previous {
            previous.proc
        } else {
            let proc = chance > 0. && battle.rng_draw() < chance;
            battle.actor_mut(source).content_mut().insert(PierceRoll {
                volley: damage.source_attack,
                proc,
            });
            proc
        };
        if proc {
            damage.amount *= scale;
            damage.mark::<PierceRoll>(source);
        }
    }
    if front > 0. && front != 1. {
        let actor = &battle.actors()[source];
        let (row, col) = actor.tile();
        let (fr, fc) = actor.front_tile();
        let facing = (fr - row, fc - col);
        if battle.actors()[target].body_tiles().any(|(r, c)| {
            let (dr, dc) = (r - row, c - col);
            dr * facing.1 == dc * facing.0 && dr * facing.0 + dc * facing.1 >= 0
        }) {
            damage.amount *= front;
            damage.can_dodge = false;
        }
    }
}

fn is_sniper(ally: &simcore_engine::engine::Actor) -> bool {
    ally.is_operator() && ally.profession() == Some("SNIPER")
}

/// A stronger 交叉火力 from another source stays while it is still running.
fn blocked_by_stronger(battle: &Battle, ally: usize, source: usize, amount: f64) -> bool {
    battle.actors()[ally].buffs().iter().any(|buff| {
        buff.key == CROSSFIRE
            && buff.source != Some(source)
            && buff.left > 0.05
            && n(buff.mods(), "atkPct", 0.) > amount
    })
}

// Field aura: 交叉火力 for the deployed 【狙击】 allies, except isolated ones.
fn crossfire(battle: &mut Battle, source: usize, amount: f64) {
    let actor = &battle.actors()[source];
    if !actor.alive || actor.hidden {
        return;
    }
    let snipers: Vec<_> = battle
        .actors()
        .iter()
        .enumerate()
        .filter(|&(i, ally)| {
            !ally.is_enemy()
                && ally.alive
                && !ally.hidden
                && !ally.device
                && (i == source || !ally.is_isolated())
                && is_sniper(ally)
        })
        .map(|(i, _)| i)
        .collect();
    if !snipers.iter().any(|&ally| ally != source) {
        return;
    }
    for ally in snipers {
        if blocked_by_stronger(battle, ally, source, amount) {
            continue;
        }
        let mut buff = Buff::new(CROSSFIRE, json!({"atkPct":amount}));
        buff.source = Some(source);
        buff.left = AURA_EVERY + 0.1; // outlasts the refresh interval
        battle.actor_mut(ally).put(buff);
    }
}

// Every 【狙击】 operator of her squad gets the lasting buff when there is another one in the squad.
// The empty roster talent placed by `configure` is filled in at the same place in the order for snipers and
// dropped for the rest. A later 黑 gives it again: an equal value is replaced in place and becomes hers.
fn squad_crossfire(battle: &mut Battle, source: usize, amount: f64) {
    let seat = battle.actors()[source].field_seat();
    // (j, seq, placeholder): every squad member's 交叉火力 — the empty placeholder, or one an earlier 黑 filled.
    let held: Vec<(usize, u64, bool)> = battle
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.field_seat() == seat)
        .filter_map(|(j, a)| {
            a.buffs()
                .iter()
                .find(|buff| buff.key == CROSSFIRE && buff.persist)
                .map(|buff| (j, buff.seq, n(buff.mods(), "atkPct", 0.) == 0.))
        })
        .collect();
    let give = held
        .iter()
        .any(|&(j, _, _)| j != source && is_sniper(&battle.actors()[j]));
    for (j, seq, placeholder) in held {
        if give && is_sniper(&battle.actors()[j]) && !blocked_by_stronger(battle, j, source, amount)
        {
            let mut buff = Buff::new(CROSSFIRE, json!({"atkPct":amount}));
            buff.seq = seq; // the instance configure placed
            buff.source = Some(source);
            buff.persist = true;
            battle.actor_mut(j).put(buff);
        } else if placeholder {
            battle.actor_mut(j).remove_by_seq(seq);
        }
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_damage_hit.on(0, false, hit);
    hooks
        .on_damage_taken
        .on(0, false, |battle, target, damage, _| {
            let Some(source) = damage.source.filter(|&i| damage.marked_by::<PierceRoll>(i)) else {
                return;
            };
            let Some(config) = battle.actors()[source].unit_config::<Schwarz>() else {
                return;
            };
            if config.cut > 0. && battle.actors()[target].hp() > 0. {
                let mut event = StatusEvent::new(Status::DefDown, config.duration);
                event.value = Some(config.cut);
                battle.apply_status(Some(source), target, event);
            }
        });
    // The roster's shwaz fill their placeholders before the opening state (install_unit comes after it); one
    // arriving from the hand mid-battle does it at its install_unit below.
    hooks.on_roster_setup.on(0, false, |battle| {
        for source in 0..battle.actors().len() {
            if let Some(c) = battle.actors()[source]
                .unit_config::<Schwarz>()
                .filter(|c| c.squad && c.crossfire > 0.)
            {
                let amount = c.crossfire;
                squad_crossfire(battle, source, amount);
            }
        }
    });
    hooks.install_unit.on(0, false, |battle, source| {
        let Some(config) = battle.actors()[source]
            .unit_config::<Schwarz>()
            .filter(|c| c.crossfire > 0.)
        else {
            return;
        };
        let (amount, squad) = (config.crossfire, config.squad);
        if squad {
            // Only a 黑 from the hand still has placeholders here (the roster's filled theirs at roster setup).
            let pending = battle.actors().iter().any(|a| {
                a.buffs().iter().any(|buff| {
                    buff.key == CROSSFIRE && buff.persist && n(buff.mods(), "atkPct", 0.) == 0.
                })
            });
            if pending {
                squad_crossfire(battle, source, amount);
            }
        } else {
            battle.every_owned_effect(source, AURA_EVERY, true, move |battle| {
                crossfire(battle, source, amount);
                true
            });
        }
    });
}
