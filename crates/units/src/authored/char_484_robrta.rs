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
    layers: i32,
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

/// The device covers the melee tile ahead. Successive occupants share its remaining shield charges.
fn aura(b: &mut Battle, i: usize, c: Device) {
    let layers = b.actors()[i].content().get::<Charge>().map_or(0, |s| s.layers);
    let front = b.tiles_in_grid(i, &[[0, 1]]).next().filter(|&p| b.battlefield().can_stand(p));
    let on = b.actors()[i].alive;
    let stands = |b: &Battle, j: usize| {
        let a = &b.actors()[j];
        on && a.alive
            && !a.hidden
            && (a.is_operator() || a.is_summon())
            && !a.is_device()
            && a.key() != ID
            && Some(a.tile()) == front
    };
    let all = 0..b.actors().len();
    if c.def > 0. {
        b.lease_strongest(all.clone(), "robrta:def", i, c.def, stands, |_, _| json!({"defPct":c.def}));
    }
    let key = format!("robrta:shield:{}", i + 1);
    for j in all {
        let want = layers > 0 && stands(b, j);
        let held = b.actors()[j].buffs().iter().any(|f| f.key == key);
        if want && !held {
            let mut v = Buff::new(&key, Value::Null);
            v.shield = layers;
            v.injury.priority = 1000;
            v.injury.observe = Some(track_shield);
            v.source = Some(i);
            b.actor_mut(j).put(v);
        } else if held && !want {
            b.actor_mut(j).remove(&key);
        }
    }
}

fn track_shield(b: &mut Battle, bearer: usize, buff: &Buff, _: &DamageEvent, _: f64, _: bool) {
    let device = buff.source.unwrap();
    b.actor_mut(device).content_mut().get_or_default::<Charge>().layers = buff.shield;
    if buff.shield == 0 {
        b.actor_mut(bearer).remove(&buff.key);
    }
}

fn install_device(b: &mut Battle, unit: usize) {
    let c = *b.actors()[unit].unit_config::<Device>().unwrap();
    b.hooks_mut().on_deploy.on_owned(unit, 0, false, |b, deployed, _| {
        if b.hook_owner() == Some(deployed) {
            let c = *b.actors()[deployed].unit_config::<Device>().unwrap();
            b.actor_mut(deployed).content_mut().insert(Charge { layers: c.pool });
            b.start_token_countdown(deployed, c.life);
        }
    });
    b.hold_aura_on(unit, Watch::ANYONE, move |b| aura(b, unit, c));
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Owner>() {
            b.set_device_stock(i, c.cap, 0.);
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Owner>() {
            b.recharge_devices(i, c.cap);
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
            let c = *c;
            aura(b, i, c);
            b.return_stocked_device(i, c.delay, RedeployCost::Base)
        }
    });
}
