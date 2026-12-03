use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DeathReason, SpGainOptions, SpSource};
use std::rc::Rc;

const S1: &str = "skcom_charge_cost[3]";
const S2: &str = "skchr_siege_2";
const S3: &str = "skchr_siege_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const X5: [[i32; 2]; 5] = [[1, 0], [0, -1], [0, 0], [0, 1], [-1, 0]];
const AURA: &str = "talent:siege:pioneers";
const BLOCK: &str = "trait:siege:block";

#[derive(Debug)]
struct Siege {
    aura_atk: f64,
    aura_def: f64,
    own_sp: f64,
    other_sp: f64,
    death_grid: Range,
    block_atk: f64,
    block_def: f64,
    dp: f64,
    stun: f64,
    stun_chance: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Instant;
            skill.rule = SkillTrigger::SpFull;
        }
        S2 => {
            skill.kind = instant_kind(skill.charges);
            skill.range = Some(grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| X5.to_vec()));
            skill.attack.all_in_range = true;
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        S3 => {
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
            push_mod(
                &mut skill.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false),
            );
        }
        _ => unreachable!("registered Siege skill"),
    }
    let first = &d["namedTalents"][0]["bb"];
    let second = &d["namedTalents"][1];
    let tr = &d["traitBb"];
    let block_atk = n(tr, "atk", 0.);
    let block_def = n(tr, "def", 0.);
    let self_module = block_atk != 0. && unit.tier == 6 && yes(d, "golden");
    let (aura_atk, aura_def) = if self_module {
        // The SOL-X stage 3 blackboard replaces both base keys. Restore the
        // backups.json values for the selected potential, and keep the replacement as self bonus.
        let base = if n(&d["loadout"], "potential", 6.) >= 4. {
            0.1
        } else {
            0.08
        };
        unit.talents.push(Talent::Permanent {
            key: "talent:siege:self".into(),
            mods: vec![
                ("atkPct".into(), n(first, "atk", 0.)),
                ("defPct".into(), n(first, "def", 0.)),
            ],
        });
        (base, base)
    } else {
        (n(first, "atk", 0.), n(first, "def", 0.))
    };
    if block_atk != 0. || block_def != 0. {
        unit.install_owned_hooks = Some(install_block);
    }
    unit.kit_config = Some(Rc::new(Siege {
        aura_atk,
        aura_def,
        own_sp: n(&second["bb"], "sp", 0.),
        other_sp: n(&d["moduleTalents"], "sp", 0.),
        death_grid: grid(&second["rangeGrid"]).unwrap_or_else(|| X5.to_vec()),
        block_atk,
        block_def,
        dp: n(bb, "cost", 0.),
        stun: n(bb, "attack@stun", 0.),
        stun_chance: n(bb, "attack@buff_prob", 0.),
    }));
    Ok(())
}

fn pioneers(b: &Battle, owner: usize) -> impl Iterator<Item = usize> + '_ {
    allies_for(b, owner).into_iter().filter(|&i| {
        let a = &b.actors()[i];
        a.is_operator() && a.profession() == Some("PIONEER")
    })
}

fn aura(b: &mut Battle, i: usize, atk: f64, def: f64) {
    if !b.actors()[i].alive {
        return;
    }
    for target in pioneers(b, i).collect::<Vec<_>>() {
        let stronger = b.actors()[target].buffs().iter().any(|buff| {
            buff.key == AURA
                && buff.left > 0.05
                && buff.source.is_some_and(|source| {
                    source != i
                        && b.actors()[source]
                            .unit_config::<Siege>()
                            .is_some_and(|c| c.aura_atk > atk)
                })
        });
        if !stronger {
            let mut buff = Buff::new(AURA, json!({"atkPct": atk, "defPct": def}));
            buff.left = 0.6; // tier1.js installAura: default 0.5 s plus 0.1 s.
            buff.source = Some(i);
            b.actor_mut(target).put(buff);
        }
    }
}

fn toggle_block(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Siege>() else {
        return;
    };
    if c.block_atk == 0. && c.block_def == 0. {
        return;
    }
    let has = a.buffs().iter().any(|buff| buff.key == BLOCK);
    let want = a.alive && a.is_blocking();
    if want && !has {
        let buff = Buff::new(BLOCK, json!({"atkPct": c.block_atk, "defPct": c.block_def}));
        b.actor_mut(i).put(buff);
    } else if !want && has {
        b.actor_mut(i).remove(BLOCK);
    }
}

// tier1.js toggleBuff: her own tick, battleStart and deploy listeners (installed with her kit,
// so after the listeners every kit registers globally).
fn install_block(b: &mut Battle, owner: usize) {
    let h = b.hooks_mut();
    h.on_tick.on_owned(owner, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        toggle_block(b, i);
    });
    h.on_battle_start.on_owned(owner, 0, false, |b| {
        let i = b.hook_owner().unwrap();
        toggle_block(b, i);
    });
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            toggle_block(b, i);
        }
    });
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Siege>() {
            let (atk, def) = (c.aura_atk, c.aura_def);
            if atk != 0. || def != 0. {
                b.every_owned_effect(i, 0.5, true, move |b| {
                    aura(b, i, atk, def);
                    true
                });
            }
        }
    });
    h.on_death_context.on(0, false, |b, target, reason, _, _| {
        if reason != DeathReason::Killed || !b.actors()[target].is_enemy() {
            return;
        }
        for i in 0..b.actors().len() {
            let a = &b.actors()[i];
            let Some(c) = a
                .unit_config::<Siege>()
                .filter(|c| a.alive && c.own_sp > 0.)
            else {
                continue;
            };
            if !b.inside_range(i, target, &c.death_grid) {
                continue;
            }
            let (own, other) = (c.own_sp, c.other_sp);
            if !(a.active
                && a.skill_definition()
                    .is_some_and(|s| s.kind == SkillKind::Duration))
            {
                b.gain_skill_points(i, own, SpSource::Init, SpGainOptions::IGNORE_LOCK);
            }
            if other > 0. {
                let mates: Vec<_> = pioneers(b, i).filter(|&j| j != i).collect();
                if !mates.is_empty() {
                    let mate = mates[(b.rng_draw() * mates.len() as f64) as usize];
                    b.gain_skill_points(mate, other, SpSource::Talent, SpGainOptions::default());
                }
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Siege>().filter(|c| c.dp > 0.) {
            b.add_dp(i, c.dp);
        }
    });
    h.on_main_attack_hit.on(0, false, |b, i, j, impact| {
        if impact.is_skill()
            && b.actors()[j].alive
            && b.actors()[j].is_enemy()
            && let Some(c) = b.actors()[i].unit_config::<Siege>().filter(|c| c.stun > 0.)
        {
            let (chance, duration) = (c.stun_chance, c.stun);
            if b.rng_draw() < chance {
                b.status(i, j, Status::Stun, duration);
            }
        }
    });
}
