// Deployment skills of 傀影 and his placed twin.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, PushDirection, StatusEvent};

pub(super) const SKILLS: &[&str] = &["skchr_phatom_1", "skchr_phatom_2", "skchr_phatom_3"];
const TWIN: &str = "token_10007_phatom_twin";
const X4: &[[i32; 2]] = &[
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];
#[derive(Clone, Debug)]
struct Phantom {
    effect: DeploySkill,
    twin: bool,
    both: f64,
    lonely: f64,
    redeploy: f64,
}
#[derive(Clone, Debug)]
enum DeploySkill {
    Evade {
        duration: f64,
        prob: f64,
        barrier: f64,
    },
    Opus {
        count: usize,
        attack: f64,
    },
    Raid {
        tiles: Vec<[i32; 2]>,
        scale: f64,
        force: f64,
        durations: [f64; 3],
    },
}

fn effect(d: &Value) -> Result<DeploySkill, String> {
    let skill = &d["skill"];
    let bb = &skill["bb"];
    Ok(match skill["id"].as_str() {
        Some("skchr_phatom_1" | "sktok_phatom_1") => DeploySkill::Evade {
            duration: n(bb, "duration", 10.),
            prob: n(bb, "prob", 0.),
            barrier: n(bb, "hp_ratio", 0.),
        },
        Some("skchr_phatom_2" | "sktok_phatom_2") => DeploySkill::Opus {
            count: n(bb, "times", 0.).floor() as usize,
            attack: n(bb, "atk", 0.),
        },
        Some("skchr_phatom_3" | "sktok_phatom_3") => DeploySkill::Raid {
            tiles: grid(&skill["rangeGrid"]).unwrap_or_else(|| X4.to_vec()),
            scale: n(bb, "atk_scale", 0.),
            force: n(bb, "force", 0.),
            durations: [n(bb, "sluggish", 0.), n(bb, "stun", 0.), n(bb, "root", 0.)],
        },
        _ => return Err("unsupported Phantom deployment skill".into()),
    })
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    s.kind = SkillKind::Passive;
    u.kit_config = Some(std::sync::Arc::new(Phantom {
        effect: effect(d)?,
        twin: false,
        both: 0.,
        lonely: n(&d["traitBb"], "atk", 0.),
        redeploy: 0.,
    }));
    u.skill_attack_mode = Some(|a| a.attack_mode() != 0);
    u.install_owned_hooks = Some(install_owned);
    u.board_token = Some(|_, u, d| {
        if u.id != TWIN {
            return Ok(false);
        }
        let mut sk = skill_definition(&d["skill"])?;
        sk.kind = SkillKind::Passive;
        u.skill = Some(sk);
        u.initial_token_flags
            .after
            .push(("phatom:twin:abnormal", json!({"noHeal":true})));
        let talents = d["talents"].as_array().into_iter().flatten();
        let bonus = |key: &str| {
            talents
                .clone()
                .find_map(|t| num(&t["bb"][key]))
                .unwrap_or(0.)
        };
        u.kit_config = Some(std::sync::Arc::new(Phantom {
            effect: effect(d)?,
            twin: true,
            both: bonus("atk"),
            lonely: 0.,
            redeploy: (u.stats.respawn_time + bonus("respawn_time")).max(0.),
        }));
        u.install_owned_hooks = Some(install_owned);
        Ok(true)
    });
    Ok(())
}
fn twins(b: &Battle, owner: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.summon_owner() == Some(owner) && a.unit_config::<Phantom>().is_some_and(|v| v.twin)
        })
        .map(|(j, _)| j)
        .collect()
}
fn key(twin: bool) -> &'static str {
    if twin {
        "phatom:twin:skill"
    } else {
        "phatom:skill"
    }
}
fn toggle(b: &mut Battle, i: usize, key: &str, bonus: f64) {
    let a = b.actor_mut(i);
    if !a.alive || bonus == 0. {
        a.remove(key);
    } else if !a.buffs.iter().any(|v| v.key == key) {
        a.put(Buff::new(key, json!({"atkPct":bonus})));
    }
}
// No operator stands beside this unit; summons and devices do not count.
pub(super) fn no_operator_beside(b: &Battle, i: usize) -> bool {
    let (r, c) = b.actors()[i].tile();
    !b.actors().iter().any(|a| {
        let (y, x) = a.tile();
        a.alive
            && !a.is_enemy()
            && !a.device
            && !a.is_summon()
            && (r - y).abs() + (c - x).abs() == 1
    })
}

fn lonely_buff(b: &mut Battle, i: usize) {
    let p = b.actors()[i].unit_config::<Phantom>().unwrap();
    let bonus = if no_operator_beside(b, i) {
        p.lonely
    } else {
        0.
    };
    toggle(b, i, "trait:phatom:lonely", bonus);
}

fn both_buff(b: &mut Battle, i: usize) {
    let p = b.actors()[i].unit_config::<Phantom>().unwrap();
    let both = if p.twin {
        if b.actors()[i]
            .summon_owner()
            .is_some_and(|host| b.actors()[host].alive)
        {
            p.both
        } else {
            0.
        }
    } else {
        twins(b, i)
            .into_iter()
            .find(|&j| b.actors()[j].alive)
            .and_then(|j| b.actors()[j].unit_config::<Phantom>())
            .map_or(0., |p| p.both)
    };
    toggle(b, i, "module:phatom:both", both);
}
// 傀影 and his twin apply the selected skill's deployment effect in the same way.
fn deploy_effect(b: &mut Battle, i: usize, cfg: Phantom) {
    if cfg.twin {
        b.set_summon_redeploy_period(i, cfg.redeploy);
    }
    let key = key(cfg.twin);
    match cfg.effect {
        DeploySkill::Evade {
            duration,
            prob,
            barrier,
        } if duration > 0. => night_phantom(b, i, key, duration, prob, barrier),
        DeploySkill::Opus { count, attack } if count > 0 && attack != 0. => {
            bloody_opus(b, i, key, count, attack)
        }
        DeploySkill::Raid {
            tiles,
            scale,
            force,
            durations,
        } => night_raid(b, i, &tiles, scale, force, durations),
        _ => {}
    }
}
// S1: physical evasion and a barrier.
fn night_phantom(b: &mut Battle, i: usize, key: &str, duration: f64, prob: f64, barrier: f64) {
    if prob > 0. {
        let mut v = Buff::new(&format!("{key}:evade"), json!({"dodgePhys":prob}));
        v.left = duration;
        b.actor_mut(i).put(v);
    }
    if barrier > 0. {
        let mut v = Buff::new(&format!("{key}:shield"), Value::Null);
        v.left = duration;
        v.set_absorption(b.actors()[i].max_hp() * barrier);
        v.injury.shield_types = Some(&[DamageType::Phys]);
        b.actor_mut(i).put(v);
    }
}
// S2: a stack of ATK bonuses.
fn bloody_opus(b: &mut Battle, i: usize, key: &str, count: usize, attack: f64) {
    let mut v = Buff::new(key, json!({"atkPct":attack}));
    v.stacks = count;
    b.actor_mut(i).put(v);
}
fn opus_left(b: &Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    a.unit_config::<Phantom>().is_some_and(|c| a.buffs().iter().any(|v| v.key == key(c.twin)))
}
fn night_raid(
    b: &mut Battle,
    i: usize,
    tiles: &[[i32; 2]],
    scale: f64,
    force: f64,
    durations: [f64; 3],
) {
    // Enemies are taken in field order, without target sorting. One draw picks the effect for all of them.
    let foes = b.grid_targets_unsorted(i, tiles, true);
    let draw = (b.rng_draw() * 3.).floor() as usize;
    for j in foes {
        if !b.actors()[j].alive {
            continue;
        }
        if scale > 0. {
            let mut d = night_raid_hit(i, b.actors()[i].s.atk * scale);
            d.tags = vec!["skill", "phatom:raid"];
            d.is_skill = true;
            b.deal_damage(j, d);
        }
        if b.actors()[j].alive {
            b.push_enemy(i, j, force, PushDirection::Away, false);
        }
        if b.actors()[j].alive && durations[draw] > 0. {
            b.apply_status(
                Some(i),
                j,
                StatusEvent::new(
                    [Status::Sluggish, Status::Stun, Status::Bind][draw],
                    durations[draw],
                ),
            );
        }
    }
}
fn install_owned(b: &mut Battle, i: usize) {
    let p = b.actors()[i].unit_config::<Phantom>().unwrap();
    let (twin, both, lonely, opus) = (
        p.twin,
        p.both,
        p.lonely,
        matches!(p.effect, DeploySkill::Opus { .. }),
    );
    if !twin {
        b.hooks_mut().on_death.on_owned(i, 0, false, |b, i| {
            if b.hook_owner() != Some(i) {
                return;
            }
            for j in twins(b, i) {
                if b.actors()[j].alive {
                    b.withdraw_token(j);
                }
            }
        });
        install_both(b, i);
    }
    if opus {
        b.hooks_mut()
            .on_damaged
            .from_unit(i, 0, false, |b, i, j, kind, _, _, _| {
                if kind == DamageType::Element || !b.actors()[j].is_enemy() {
                    return;
                }
                let Some(c) = b.actors()[i].unit_config::<Phantom>() else {
                    return;
                };
                let key = key(c.twin);
                let a = b.actor_mut(i);
                if let Some(mut buff) = a.buffs.iter().find(|v| v.key == key).cloned() {
                    if buff.stacks > 1 {
                        buff.stacks -= 1;
                        a.put(buff);
                    } else {
                        a.remove(key);
                    }
                }
            });
    }
    if opus {
        b.hooks_mut().on_attack_end.on_owned(i, 0, false, |b, i| {
            if b.hook_owner() == Some(i) && !opus_left(b, i) {
                b.switch_attack_mode(i, 0);
            }
        });
        b.hooks_mut().on_deploy.on_owned(i, -11, false, |b, i, _| {
            if b.hook_owner() == Some(i) && !opus_left(b, i) {
                b.switch_attack_mode(i, 0);
            }
        });
    }
    b.hooks_mut().on_deploy.on_owned(i, -10, false, |b, i, _| {
        // A 【移动】 does not trigger the deployment skill.
        if b.hook_owner() != Some(i) || b.actors()[i].is_move_deployment() {
            return;
        }
        if let Some(c) = b.actors()[i].unit_config::<Phantom>().cloned() {
            deploy_effect(b, i, c);
        }
    });
    if twin {
        if both != 0. {
            install_both(b, i);
        }
        b.hooks_mut().on_death.on_owned(i, -10, false, |b, i| {
            if b.hook_owner() != Some(i) {
                return;
            }
            b.keep_token_tile(i);
        });
    } else if lonely != 0. {
        b.hooks_mut().on_tick.watch(i, Watch::ALLIES, |b, _| {
            lonely_buff(b, b.hook_owner().unwrap());
        });
        b.hooks_mut().on_battle_start.on_owned(i, 0, false, |b| {
            lonely_buff(b, b.hook_owner().unwrap());
        });
        b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                lonely_buff(b, i);
            }
        });
    }
}

fn install_both(b: &mut Battle, i: usize) {
    b.hooks_mut().on_tick.watch(i, Watch::ALLIES, |b, _| {
        both_buff(b, b.hook_owner().unwrap());
    });
    b.hooks_mut().on_battle_start.on_owned(i, 0, false, |b| {
        both_buff(b, b.hook_owner().unwrap());
    });
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            both_buff(b, i);
        }
    });
}

fn night_raid_hit(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        Some(source),
        DamageType::Phys,
        amount,
        DamagePath::Melee,
        AttackType::Normal,
    )
}

#[test]
fn night_raid_hit_classification() {
    let hit = night_raid_hit(1, 10.);
    assert_eq!(
        (hit.kind, hit.path, hit.attack_type),
        (DamageType::Phys, DamagePath::Melee, AttackType::Normal),
    );
}
