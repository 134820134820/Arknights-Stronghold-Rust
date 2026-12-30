use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, DamageEvent, StatusEvent};

const S1: &str = "skchr_shwaz_1";
const S2: &str = "skchr_shwaz_2";
const S3: &str = "skchr_shwaz_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const CROSSFIRE: &str = "talent:shwaz:crossfire";

#[derive(Debug)]
struct Schwarz {
    scale: f64,
    cut: f64,
    duration: f64,
    normal_chance: f64,
    skill_chance: f64,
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
        // At ARC-Y stage 1 the talent's `atk_scale` holds the trait's 105%; the talent itself is 160%.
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
            mods: vec![("atkPct".into(), crossfire)],
            covers: |_, _, profession| profession == "SNIPER",
            sourced: true,
            at_least: 2,
            adds: false,
        });
    }
    let normal_chance = n(t0, "prob", 0.);
    unit.kit_config = Some(std::sync::Arc::new(Schwarz {
        scale,
        cut: -n(t0, "def", 0.),
        duration: n(t0, "defdown_duration", 5.),
        normal_chance,
        skill_chance: n(bb, "talent@prob", normal_chance),
        crossfire,
        squad,
    }));
    Ok(())
}

fn hit(battle: &mut Battle, target: usize, damage: &mut DamageEvent) {
    let Some(source) = damage.source.filter(|_| {
        damage.is_attack() && damage.kind != DamageType::Element && battle.actors()[target].is_enemy()
    }) else {
        return;
    };
    let Some(config) = battle.actors()[source].unit_config::<Schwarz>() else {
        return;
    };
    let (scale, cut, duration) = (config.scale, config.cut, config.duration);
    if !damage.off_target {
        let chance = if damage.is_skill {
            config.skill_chance
        } else {
            config.normal_chance
        };
        let previous = battle.actors()[source]
            .content()
            .get::<PierceRoll>()
            .filter(|roll| damage.source_attack().is_some() && roll.volley == damage.source_attack());
        let proc = if let Some(previous) = previous {
            previous.proc
        } else {
            let proc = chance > 0. && battle.rng_draw() < chance;
            battle.actor_mut(source).content_mut().insert(PierceRoll {
                volley: damage.source_attack(),
                proc,
            });
            proc
        };
        if proc {
            damage.amount *= scale;
            if cut > 0. {
                let mut event = StatusEvent::new(Status::DefDown, duration);
                event.value = Some(cut);
                event.group = Some("shwaz:defDown");
                battle.apply_status(Some(source), target, event);
            }
        }
    }
}

fn is_sniper(ally: &simcore_engine::engine::Actor) -> bool {
    ally.is_operator() && ally.profession() == Some("SNIPER")
}

/// A stronger 交叉火力 from another source stays while it is still running.
// Field aura: 交叉火力 for the deployed 【狙击】 allies, except isolated ones.
fn crossfire(battle: &mut Battle, source: usize, amount: f64) {
    let actor = &battle.actors()[source];
    let on = actor.alive && !actor.hidden;
    let mut snipers = battle.aura_allies(source, CROSSFIRE, on, |b, j| is_sniper(&b.actors()[j]));
    if !snipers.iter().any(|&ally| ally != source) {
        snipers.clear();
    }
    // the squad-wide crossfire a 黑 with ARC-X brings is stronger, and stays off the field too
    snipers.retain(|&j| {
        !battle.actors()[j].buffs().iter().any(|buff| buff.key == CROSSFIRE && buff.persist)
    });
    battle.lease_on(&snipers, CROSSFIRE, source, amount, || json!({"atkPct":amount}));
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_damage_hit.from_kit::<Schwarz>(0, false, hit);
    hooks.install_unit.on(0, false, |battle, source| {
        if let Some(amount) = battle.actors()[source]
            .unit_config::<Schwarz>()
            .filter(|c| c.crossfire > 0. && !c.squad)
            .map(|c| c.crossfire)
        {
            battle.hold_aura_on(source, Watch::ANYONE, move |battle| crossfire(battle, source, amount));
        }
    });
}
