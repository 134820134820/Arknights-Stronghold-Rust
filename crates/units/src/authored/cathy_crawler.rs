use simcore_engine::engine::{Cadence, Schedule};
use super::*;
use simcore_engine::engine::{Actor, Battle};
const DEVICE: &str = "token_10041_cathy_catsld";
const SHIELD: &str = "cathy:shield";
pub(super) struct Overclock(pub Option<f64>);
#[derive(Clone, Copy, Debug)]
struct Crawler {
    maximum: f64,
    refill: f64,
    idle: f64,
    period: f64,
}
#[derive(Default, Debug)]
struct Connection {
    patient: Option<usize>,
    /// The interval runs from here: the connection, then the patient's latest hit.
    since: f64,
    refills: Option<Schedule>,
    /// The next refill of S2's aura while it is on the patient.
    boost: Option<Schedule>,
}

pub(super) fn configure(
    _: &UnitContent,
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
    unit.install_owned_hooks = Some(install_owner);
    unit.kit_config = Some(std::sync::Arc::new(Crawler {
        maximum: n(bb, "max_shield_ratio", 0.),
        refill,
        idle: n(bb, "interval", 0.),
        period: n(bb, "catsld_t_1[timer][interval].interval", 1.).max(simcore_engine::engine::CLIP_FRAME),
    }));
    unit.profile.no_attack = true;
    unit.initial_token_flags.after.push(("token:catDevice", json!({"invulnerable":true})));
    Ok(true)
}
// Only a living deployed operator can be connected.
fn valid(a: &Actor) -> bool {
    a.alive && !a.hidden && !a.device && !a.is_enemy() && !a.is_summon()
}
fn disconnect(b: &mut Battle, i: usize) {
    let link = b.actor_mut(i).content_mut().get_or_default::<Connection>();
    if let Some(j) = link.patient.take() {
        b.actor_mut(j).remove(SHIELD);
    }
}
fn overclocked(b: &Battle) -> Option<f64> {
    b.actors().iter().find_map(|a| {
        (a.alive && a.active).then(|| a.unit_config::<Overclock>()?.0)?
    })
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
// Each hit restarts the 5 s wait. Refills begin 1 s after the wait and repeat every second.
// During Catherine's S2 only the skill refills, immediately and then every second regardless of hits.
// The device reconnects as soon as its patient is gone.
fn tick(b: &mut Battle, i: usize, c: Crawler) -> bool {
    if !b.actors()[i].alive {
        return false;
    }
    let Some(j) = b.actors()[i]
        .content()
        .get::<Connection>()
        .and_then(|p| p.patient)
        .filter(|&j| {
            let a = &b.actors()[j];
            valid(a) && b.range_tiles_of(i).any(|tile| tile == a.tile())
        })
    else {
        disconnect(b, i);
        pick(b, i);
        return true;
    };
    let overclock = overclocked(b);
    let now = b.time();
    let hit = b.actors()[j].last_hit_time();
    let state = b.actor_mut(i).content_mut().get_or_default::<Connection>();
    if hit > state.since {
        (state.since, state.refills) = (hit, None);
    }
    let refill = state.refills.get_or_insert_with(|| Cadence::delayed(c.period).starting(state.since + c.idle)).due(now);
    let ratio = if let Some(raised) = overclock {
        let clock = state.boost.get_or_insert_with(|| Cadence::immediate(c.period).starting(now));
        clock.due(now).then_some(raised)
    } else {
        state.boost = None;
        refill.then_some(c.refill)
    };
    if let Some(ratio) = ratio {
        give(b, i, j, c.period * ratio);
    }
    true
}
// Entry point called by the host kit.
pub(super) fn install(_: &mut Hooks) {}

fn install_owner(b: &mut Battle, owner: usize) {
    let dt = b.dt();
    let c = *b.actors()[owner].unit_config::<Crawler>().unwrap();
    b.hooks_mut()
        .on_deploy
        .on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                pick(b, i);
            }
        });
    b.schedule_periodic(Cadence::delayed(dt), Some(owner), move |b| tick(b, owner, c));
    b.hooks_mut().on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            disconnect(b, i);
        }
    });
}
