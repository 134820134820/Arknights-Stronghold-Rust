use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, RedeployCost, hooks::Hooks};
#[derive(Debug)]
struct Owner {
    cap: f64,
    recharge: f64,
}
#[derive(Debug, Clone, Copy)]
struct Device {
    def: f64,
    life: f64,
    delay: f64,
    pool: i32,
}
#[derive(Debug, Default)]
struct Charge {
    until: f64,
    remaining: i32,
    patient: Option<usize>,
}
const ID: &str = "token_10018_robrta_mach";

pub(super) const SKILLS: &[&str] = &["skchr_robrta_1", "skchr_robrta_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    if skill.id == "skchr_robrta_1" {
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.0));
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.0));
    } else {
        push_mod(&mut skill.mods, "blockCnt", n(bb, "block_cnt", 0.0));
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.0));
        skill.attack.enabled = true;
        skill.attack.no_attack = true;
    }
    unit.kit_config = Some(std::sync::Arc::new(Owner {
        cap: (n(&d["namedTalents"][0]["bb"], "cnt", 3.) + n(&d["traitBb"], "cnt", 0.))
            .floor()
            .max(1.),
        recharge: if skill.id.ends_with("_2") {
            n(bb, "robrta_s_2[recharge].cnt", 1.)
        } else {
            0.
        },
    }));
    unit.board_token = Some(|_, u, d| {
        if u.id != ID {
            return Ok(false);
        }
        let talents = d["talents"].as_array().into_iter().flatten();
        let t = talents
            .clone()
            .find(|t| !t["bb"]["def"].is_null())
            .or_else(|| talents.clone().find(|t| !t["bb"]["duration"].is_null()))
            .unwrap_or(&Value::Null);
        let desc = t["description"]
            .as_str()
            .or(t["desc"].as_str())
            .unwrap_or("");
        let pool = desc
            .match_indices('层')
            .find_map(|(end, _)| {
                let digits = desc[..end]
                    .trim_end_matches(|c: char| c.is_ascii_digit())
                    .len();
                desc[digits..end].parse().ok()
            })
            .unwrap_or(2);
        u.profile.no_attack = true;
        u.skill = None;
        u.initial_token_flags.after.push(("trait:untargetable",json!({"untargetable":true})));
        u.install_owned_hooks = Some(install_device);
        u.kit_config = Some(std::sync::Arc::new(Device {
            def: n(&t["bb"], "def", 0.),
            life: n(&t["bb"], "duration", 0.),
            delay: u.stats.respawn_time,
            pool,
        }));
        Ok(true)
    });
    Ok(())
}

fn give(b: &mut Battle, i: usize, j: usize, c: Device) {
    let a = &b.actors()[j];
    if !a.alive
        || !(a.is_operator() || a.is_summon())
        || a.key() == ID
        || !b.battlefield().terrain_low(a.tile())
    {
        return;
    }
    let Some(state) = b.actors()[i].content.get::<Charge>() else {
        return;
    };
    let left = state.until - b.time();
    if left <= 0. {
        return;
    }
    let key = format!("robrta:shield:{}", i + 1);
    let pool = state.remaining;
    if c.def > 0. {
        b.apply_strongest(j, "robrta:def", left, c.def, json!({"defPct":c.def}), Some(i));
    }
    if pool > 0 {
        let mut v = Buff::new(&key, Value::Null);
        v.shield = pool;
        v.left = left;
        v.injury.priority = 1000;
        v.injury.observe = Some(track_shield);
        v.source = Some(i);
        b.actor_mut(j).put(v);
    }
    let s = b.actor_mut(i).content_mut().get_or_default::<Charge>();
    s.remaining = pool;
    s.patient = (pool > 0).then_some(j);
}

fn track_shield(b: &mut Battle, patient: usize, buff: &Buff, _: &DamageEvent, _: f64, _: bool) {
    let device = buff.source.unwrap();
    // The device remembers what is left of its last shield even after the bearer loses the buff.
    if let Some(charge) = b.actor_mut(device).content_mut().get_mut::<Charge>()
        && charge.patient == Some(patient)
    {
        charge.remaining = buff.shield;
    }
    if buff.shield == 0 {
        b.actor_mut(patient).remove(&buff.key);
    }
}

fn install_device(b: &mut Battle, unit: usize) {
    b.hooks_mut().on_deploy.on_owned(unit, 0, false, |b, deployed, _| {
        let unit = b.hook_owner().unwrap();
        let c = *b.actors()[unit].unit_config::<Device>().unwrap();
        let front = b.tiles_in_grid(unit, &[[0, 1]]).next();
        if deployed == unit {
            if c.life > 0. {
                let until = b.time() + c.life;
                b.actor_mut(unit).content_mut().insert(Charge {
                    until,
                    remaining: c.pool,
                    patient: None,
                });
                if let Some(target) = front.and_then(|tile| b.ally_occupying_tile(tile)) {
                    give(b, unit, target, c);
                }
            }
        } else if b.actors()[unit].alive && front == Some(b.actors()[deployed].tile()) {
            give(b, unit, deployed, c);
        }
    });
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Owner>() {
            b.set_device_stock(i, c.cap, c.cap);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i].alive {
            if let Some(c) = b.actors()[i].unit_config::<Owner>() {
                b.recharge_devices(i, c.recharge)
            }
        }
    });
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Owner>().is_some() {
            b.withdraw_owned_devices(i)
        }
    });
    h.on_death.on(-10, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Device>() {
            let delay = c.delay;
            // Both aura effects go with this device, even if its shields ran out.
            let shield = format!("robrta:shield:{}", i + 1);
            for j in 0..b.actors().len() {
                if b.actors()[j].is_enemy() {
                    continue;
                }
                b.actor_mut(j).remove(&shield);
                b.withdraw_strongest(j, "robrta:def", i);
            }
            b.return_stocked_device(i, delay, RedeployCost::Base)
        }
    });
}
