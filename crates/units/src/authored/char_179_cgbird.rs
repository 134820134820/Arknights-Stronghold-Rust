use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, BuffTicker, Flag, RedeployCost};
use std::rc::Rc;
const PHANTOM: &str = "token_10003_cgbird_bird";
const BARRIER: &str = "cgbird:barrier";
const RES: &str = "cgbird:barrierRes";
pub(super) const SKILLS: &[&str] = &["skcom_heal_up[3]", "skchr_cgbird_2", "skchr_cgbird_3"];
#[derive(Clone, Debug)]
struct Nightingale {
    mode: u8,
    res: f64,
    heal: f64,
    stock: f64,
    barrier: f64,
    duration: f64,
    barrier_res: f64,
    sanctuary: f64,
    dodge: f64,
}
#[derive(Debug, Clone, Copy)]
struct Phantom {
    delay: f64,
    prob: f64,
    hp: f64,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"];
    let bb = &d["skill"]["bb"];
    let mode =
        skill_index(SKILLS, &s.id).ok_or_else(|| format!("unknown kit skill {}", s.id))? as u8 + 1;
    let count = n(&d["moduleTalents"], "attack@max_target", 0.).floor() as usize;
    if count > 0 {
        u.profile.heal_count = count;
    }
    if let Some(g) = grid(&d["moduleRange"]) {
        u.range = g;
    }
    s.trigger_heal = Some(true);
    if mode == 2 {
        s.kind = instant_kind(s.charges);
        s.attack.enabled = true;
        s.attack.heal_scale = Some(1.);
    } else {
        s.kind = SkillKind::Duration;
        s.mods.push(("atkPct".into(), n(bb, "atk", 0.)));
        if mode == 3 {
            s.range = grid(&d["skill"]["rangeGrid"]);
        }
    }
    u.install_owned_hooks = Some(install_nightingale);
    u.kit_config = Some(Rc::new(Nightingale {
        mode,
        res: n(&t[0]["bb"], "magic_resistance", 0.),
        heal: n(&t[0]["bb"], "heal_scale", 1.),
        stock: n(&t[1]["bb"], "cnt", 0.).floor().max(0.),
        barrier: n(bb, "atk_scale", 0.),
        duration: n(bb, "duration", 0.),
        barrier_res: n(bb, "magic_resistance", 0.),
        sanctuary: n(bb, "magic_resistance", 0.),
        dodge: n(bb, "prob", 0.),
    }));
    u.board_token = Some(|_, u, d| {
        if u.id != PHANTOM {
            return Ok(false);
        }
        let bb = d["talents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t.get("bb"))
            .filter(|t| t["prob"].is_number())
            .last()
            .unwrap_or(&Value::Null);
        u.kit_config = Some(Rc::new(Phantom {
            delay: u.stats.respawn_time,
            prob: n(bb, "prob", 0.),
            hp: n(bb, "hp_ratio", 0.),
        }));
        Ok(true)
    });
    Ok(())
}
fn aura(b: &mut Battle, i: usize, key: &'static str, score: f64, mods: Value) {
    let keys = b.actors()[i].range_keys().to_vec();
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        let (r, c) = a.tile();
        if a.is_enemy()
            || !a.alive
            || a.hidden
            || a.device
            || j != i && a.flag(Flag::Isolated)
            || !keys.contains(&((r * 21 + c) as u16))
        {
            continue;
        }
        if a.buffs.iter().find(|v| v.key == key).is_some_and(|v| {
            v.left > 0.05
                && v.source.is_some_and(|o| {
                    o != i
                        && b.actors()[o].alive
                        && b.actors()[o]
                            .unit_config::<Nightingale>()
                            .is_some_and(|cfg| {
                                (if key == "talent:cgbird:res" {
                                    cfg.res + (cfg.heal - 1.) * 100.
                                } else {
                                    cfg.sanctuary
                                }) > score
                            })
                })
        }) {
            continue;
        }
        let mut v = Buff::new(key, mods.clone());
        v.left = 0.25;
        v.source = Some(i);
        b.actor_mut(j).put(v);
    }
}
fn sync(b: &mut Battle, j: usize, _: &Buff) {
    if !b.actors()[j].buffs.iter().any(|v| v.key == BARRIER) {
        b.actor_mut(j).remove(RES);
    }
}
fn install_nightingale(b: &mut Battle, owner: usize) {
    let i = owner;
    let c = b.actors()[i].unit_config::<Nightingale>().unwrap().clone();
    b.set_device_stock(i, 3., 0., false);
    if c.res > 0. || c.heal != 1. {
        let mut mods = json!({});
        if c.res != 0. {
            mods["resFlat"] = json!(c.res);
        }
        if c.heal != 1. {
            mods["healingTakenMul"] = json!(c.heal);
        }
        let score = c.res + (c.heal - 1.) * 100.;
        b.every_owned_effect(owner, 0.2, true, move |b| {
            if b.actors()[i].alive {
                aura(b, i, "talent:cgbird:res", score, mods.clone());
            }
            true
        });
    }
    if c.stock > 0. {
        let h = b.hooks_mut();
        h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
            let owner = b.hook_owner().unwrap();
            if owner == i {
                let c = b.actors()[i].unit_config::<Nightingale>().unwrap();
                b.recharge_devices(i, c.stock);
            } else if b.actors()[i].summon_owner() == Some(owner)
                && let Some(c) = b.actors()[i].unit_config::<Phantom>().copied()
            {
                if c.prob > 0. {
                    b.actor_mut(i).put(Buff::new(
                        "cgbird:phantomDodge",
                        json!({"dodgePhys":c.prob}),
                    ));
                }
                if c.hp > 0. {
                    let mut v = Buff::new("cgbird:phantomDrain", Value::Null);
                    v.ticker = Some(BuffTicker {
                        interval: 1.,
                        acc: 0.,
                        data: c.hp,
                        tick: |b, j, v| {
                            let n = b.actors()[j].max_hp() * v.ticker.unwrap().data;
                            b.lose_hp(j, n, None, &["cgbird:phantom"]);
                        },
                    });
                    b.actor_mut(i).put(v);
                }
            }
        });
        h.on_death.on_owned(owner, 0, false, |b, i| {
            let a = &b.actors()[i];
            if a.summon_owner() == b.hook_owner()
                && a.hp() <= 0.
                && let Some(c) = a.unit_config::<Phantom>()
            {
                b.return_stocked_device(i, c.delay, Some(0.25), RedeployCost::BeforeDeploy);
            }
        });
    }
    if c.mode == 3 && (c.sanctuary > 0. || c.dodge > 0.) {
        b.every_owned_effect(owner, 0.2, true, move |b| {
            if b.actors()[i].alive && b.actors()[i].active {
                aura(
                    b,
                    i,
                    "skill:cgbird:sanctuary",
                    c.sanctuary,
                    json!({"resMul":1.+c.sanctuary,"dodgeArts":c.dodge}),
                );
            }
            true
        });
    }
    if c.mode != 2 {
        return;
    }
    let h = b.hooks_mut();
    h.on_attack_heal
        .on_owned(owner, 0, false, |b, i, j, _, _, _| {
            if b.hook_owner() != Some(i) || !b.actors()[i].active || !b.actors()[j].alive {
                return;
            }
            let Some(c) = b.actors()[i]
                .unit_config::<Nightingale>()
                .filter(|c| c.mode == 2)
            else {
                return;
            };
            let shield = b.actors()[i].s.atk * c.barrier;
            let duration = c.duration;
            let res = c.barrier_res;
            if shield <= 0. || duration <= 0. {
                return;
            }
            let mut v = Buff::new(BARRIER, Value::Null);
            v.set_absorption(shield);
            v.injury.shield_types = Some(&[DamageType::Arts]);
            v.left = duration;
            v.source = Some(i);
            v.on_injury_remove = Some(sync);
            v.on_expire = Some(sync);
            let a = b.actor_mut(j);
            v.independent_limit = Some(99);
            a.put(v);
            let mut stat = Buff::new(RES, json!({"resFlat":res}));
            let held = a.buffs.iter().find(|v| v.key == RES);
            stat.left = held.map_or(duration, |v| duration.max(v.left));
            stat.source = held.map_or(Some(i), |v| v.source);
            a.put(stat);
        });
}
