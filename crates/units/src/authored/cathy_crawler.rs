use super::*;
use simcore_engine::engine::{Actor, Battle};
const DEVICE: &str = "token_10041_cathy_catsld";
const SHIELD: &str = "cathy:shield";
pub(super) struct Overclock(pub Option<f64>);
#[derive(Clone, Copy, Debug)]
struct Crawler {
    maximum: f64,
    refill: f64,
    overclock: f64,
    idle: f64,
    period: f64,
}
#[derive(Default, Debug)]
struct Connection {
    patient: Option<usize>,
    /// The interval runs from here: the connection, then the patient's latest hit.
    since: f64,
    refills: u32,
    /// The next refill of S2's aura while it is on the patient.
    boost: Option<f64>,
}

pub(super) fn configure(
    owner: &UnitContent,
    unit: &mut UnitContent,
    def: &Value,
) -> Result<bool, String> {
    if unit.id != DEVICE {
        return Ok(false);
    }
    let bb = def["talents"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| &t["bb"])
        .find(|b| b["max_shield_ratio"].is_number())
        .ok_or("missing crawler shield talent")?;
    let refill = n(bb, "shield_ratio_each_trigger", 0.);
    let overclock = owner
        .kit_config
        .as_ref()
        .and_then(|v| v.downcast_ref::<Overclock>())
        .and_then(|v| v.0)
        .unwrap_or(refill);
    unit.install_owned_hooks = Some(install_owner);
    unit.kit_config = Some(std::sync::Arc::new(Crawler {
        maximum: n(bb, "max_shield_ratio", 0.),
        refill,
        overclock,
        idle: n(bb, "interval", 0.),
        period: n(bb, "catsld_t_1[timer][interval].interval", 1.).max(simcore_engine::engine::DT),
    }));
    unit.profile.no_attack = true;
    unit.initial_token_flags.after.extend([
        ("trait:untargetable", json!({"untargetable":true})),
        ("token:catDevice", json!({"invulnerable":true})),
    ]);
    Ok(true)
}
// Only a living deployed operator can be connected.
fn valid(a: &Actor) -> bool {
    a.alive && !a.hidden && !a.device && !a.is_enemy() && !a.is_summon()
}
fn give(b: &mut Battle, i: usize, j: usize, ratio: f64) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Crawler>() else {
        return;
    };
    let hp = a
        .summon_owner()
        .map_or(a.max_hp(), |owner| b.actors()[owner].max_hp());
    let cap = hp * c.maximum;
    let amount = hp * ratio;
    if cap <= 0. || amount <= 0. {
        return;
    }
    let target = b.actor_mut(j);
    let mut shield = target
        .buffs()
        .iter()
        .find(|v| v.key == SHIELD)
        .cloned()
        .unwrap_or_else(|| {
            let mut v = Buff::new(SHIELD, Value::Null);
            v.source = Some(i);
            v
        });
    shield.set_absorption((shield.absorption() + amount).min(cap));
    target.put(shield);
}
// Visits the range in grid order. Each target can have just one live connection.
fn pick(b: &mut Battle, i: usize) {
    let target = b.range_tiles_of(i).find_map(|tile| {
        let j = b
            .actors()
            .iter()
            .position(|a| valid(a) && a.tile() == tile)?;
        (!b.actors().iter().enumerate().any(|(k, a)| {
            k != i
                && a.alive
                && a.content()
                    .get::<Connection>()
                    .is_some_and(|c| c.patient == Some(j))
        }))
        .then_some(j)
    });
    let since = b.time();
    b.actor_mut(i).content_mut().insert(Connection {
        patient: target,
        since,
        ..Default::default()
    });
    if let (Some(j), Some(c)) = (target, b.actors()[i].unit_config::<Crawler>().copied()) {
        give(b, i, j, c.maximum);
    }
}
// Every hit on the patient restarts the 5 s wait, after which the refills come 1 s apart, the first of them a
// full second later. While Catherine's S2 is on those refills do nothing and the skill refills instead: at once,
// then every second, hit or not. The device reconnects immediately when the former patient is gone.
fn tick(b: &mut Battle, i: usize, c: Crawler) -> bool {
    if !b.actors()[i].alive {
        return false;
    }
    let Some(j) = b.actors()[i]
        .content()
        .get::<Connection>()
        .and_then(|p| p.patient)
        .filter(|&j| valid(&b.actors()[j]))
    else {
        pick(b, i);
        return true;
    };
    let overclock = b.actors()[i].summon_owner().is_some_and(|o| {
        let a = &b.actors()[o];
        a.alive && a.active && a.unit_config::<Overclock>().is_some()
    });
    let now = b.time();
    let hit = b.actors()[j].last_hit_time();
    let state = b.actor_mut(i).content_mut().get_or_default::<Connection>();
    if hit > state.since {
        (state.since, state.refills) = (hit, 0);
    }
    let due = state.since + c.idle + c.period * f64::from(state.refills + 1);
    let refill = now >= due - 1e-9;
    state.refills += u32::from(refill);
    let ratio = if overclock {
        let next = state.boost.unwrap_or(now);
        let boost = now >= next - 1e-9;
        state.boost = Some(if boost { next + c.period } else { next });
        boost.then_some(c.overclock)
    } else {
        state.boost = None;
        refill.then_some(c.refill)
    };
    if let Some(ratio) = ratio {
        give(b, i, j, c.period * ratio);
    }
    true
}
// The host kit still calls this entry point.
pub(super) fn install(_: &mut Hooks) {}

fn install_owner(b: &mut Battle, owner: usize) {
    let c = *b.actors()[owner].unit_config::<Crawler>().unwrap();
    b.hooks_mut()
        .on_deploy
        .on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                pick(b, i);
            }
        });
    b.every_owned_effect(owner, simcore_engine::engine::DT, false, move |b| tick(b, owner, c));
    b.hooks_mut().on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Connection>()
                .patient = None;
        }
    });
}
