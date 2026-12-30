use super::*;
use serde_json::json;
use simcore_engine::engine::{SpGainOptions, SpSource};
const ID: &str = "token_10009_weedy_cannon";
#[derive(Debug, Clone)]
struct Cannon {
    shot: Weedy,
    force: f64,
    life: f64,
    delay: f64,
    iv: f64,
    sp: f64,
    attack: f64,
}
#[derive(Debug, Default)]
struct HostScale(f64);
#[derive(Debug, Default)]
struct Clock(HeldClock);
pub(super) fn configure(
    owner: &UnitContent,
    u: &mut UnitContent,
    d: &Value,
) -> Result<bool, String> {
    if u.id != ID {
        return Ok(false);
    }
    let mut shot = owner
        .kit_config
        .as_ref()
        .and_then(|v| v.downcast_ref::<Weedy>())
        .ok_or("missing Weedy configuration")?
        .clone();
    let bb = &d["skill"]["bb"];
    shot.atk_scale = n(bb, "atk_scale", 1.);
    shot.force = n(bb, "force", 0.);
    shot.duration = n(bb, "duration", 0.);
    shot.grid = grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| (0..=4).map(|c| [0, c]).collect());
    shot.rupture.per_tile = n(bb, "value", 0.) * n(bb, "dist", 1.);
    shot.rupture.interval = n(bb, "interval", 0.066);
    let talent = |key: &str, except: &str| {
        d["talents"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| &t["bb"])
            .find(|t| !t[key].is_null() && t[except].is_null())
            .unwrap_or(&Value::Null)
    };
    let boost = talent("base_force_level", "");
    if !d["skill"].is_null() {
        let mut sk = skill_definition(&d["skill"])?;
        sk.kind = SkillKind::Instant;
        // The cannon waits for Weedy's third skill and has no independent automatic trigger.
        sk.rule = SkillTrigger::Never;
        u.skill = Some(sk);
    }
    u.profile.priority = Some(TargetPriority::Nearest);
    u.profile.can_hit_fly = false;
    u.initial_token_flags
        .after
        .push(("trait:weedyCannon", json!({"noHeal":true})));
    u.kit_config = Some(std::sync::Arc::new(Cannon {
        shot,
        force: n(boost, "base_force_level", 0.),
        life: n(talent("duration", ""), "duration", 20.),
        delay: u.stats.respawn_time,
        iv: n(boost, "interval", 0.),
        sp: n(boost, "sp", 0.),
        attack: n(talent("atk", "base_force_level"), "atk", 0.),
    }));
    u.install_owned_hooks = Some(install_cannon);
    Ok(true)
}
fn beside(b: &Battle, a: usize, z: usize) -> bool {
    let (r, c) = b.actors()[a].tile();
    let (rr, cc) = b.actors()[z].tile();
    (r - rr).abs() + (c - cc).abs() == 1
}
fn manhattan(b: &Battle, a: usize, z: usize) -> i32 {
    let (r, c) = b.actors()[a].tile();
    let (rr, cc) = b.actors()[z].tile();
    (r - rr).abs() + (c - cc).abs()
}
// The cannon takes its target when its cast starts and fires 10 frames in, if that target is still alive.
fn aim(b: &mut Battle, j: usize) {
    let Some(c) = b.actors()[j].unit_config::<Cannon>().cloned() else {
        return;
    };
    let Some(i) = b.actors()[j].summon_owner() else {
        return;
    };
    let target = nitrogen_target(b, j, &c.shot);
    let scale = c.shot.atk_scale * b.actors()[i].attack() / b.actors()[j].attack();
    b.actor_mut(j).content_mut().get_or_default::<HostScale>().0 = scale;
    b.set_spell_targets(j, target.into_iter().collect());
}
fn shoot(b: &mut Battle, j: usize) {
    let Some(mut c) = b.actors()[j].unit_config::<Cannon>().cloned() else {
        return;
    };
    let Some(t) = b
        .spell_targets(j)
        .first()
        .copied()
        .filter(|&t| b.actors()[t].alive)
    else {
        return;
    };
    c.shot.atk_scale = b.actor_mut(j).content_mut().get_or_default::<HostScale>().0;
    nitrogen_shell(b, j, &c.shot, c.shot.force + c.force, t);
}
/// Weedy's third skill activates each available
/// cannon within the specified Manhattan distance.
pub(super) fn trigger_within(b: &mut Battle, i: usize, dist: f64) {
    for j in b.ally_indices().collect::<Vec<_>>() {
        let a = &b.actors()[j];
        if a.alive
            && a.summon_owner() == Some(i)
            && a.unit_config::<Cannon>().is_some()
            && f64::from(manhattan(b, j, i)) <= dist + 1e-9
        {
            b.activate_ready_skill(j, simcore_engine::engine::SkillActivation::Remote);
        }
    }
}
pub(super) fn install(_: &mut Hooks) {}

fn install_cannon(b: &mut Battle, j: usize) {
    let h = b.hooks_mut();
    h.on_deploy.on_owned(j, 0, false, |b, j, _| {
        if b.hook_owner() != Some(j) {
            return;
        }
        if let Some(c) = b.actors()[j].unit_config::<Cannon>() {
            b.start_token_countdown(j, c.life)
        }
    });
    h.on_death.on_owned(j, -10, false, |b, j| {
        if b.hook_owner() != Some(j) {
            return;
        }
        if let Some(c) = b.actors()[j].unit_config::<Cannon>() {
            b.respawn_hand_token_after(j, c.delay)
        }
    });
    h.on_tick.when(j, 0, Watch::ALLIES, move |b, _| {
        let Some(c) = b.actors()[j].unit_config::<Cannon>().cloned() else {
            return ON_CHANGE;
        };
        let Some(i) = b.actors()[j].summon_owner() else {
            return ON_CHANGE;
        };
        let key = format!("talent:weedy:cannonAtk:{}", j + 1);
        if !b.actors()[j].alive || !b.actors()[i].alive || !beside(b, j, i) {
            b.actor_mut(j).content_mut().get_or_default::<Clock>().0 = HeldClock::default();
            if c.attack != 0. {
                b.actor_mut(i).remove(&key)
            }
            return ON_CHANGE;
        }
        if c.attack != 0. && !b.actors()[i].buffs.iter().any(|v| v.key == key) {
            let mut m = Buff::new(&key, json!({"atkPct":c.attack}));
            m.source = Some(j);
            b.actor_mut(i).put(m);
        }
        if c.iv > 0. && c.sp > 0. {
            let (tick, dt) = (b.tick, b.dt());
            let clock = &mut b.actor_mut(j).content_mut().get_or_default::<Clock>().0;
            clock.run(dt, tick, true);
            let mut count = 0;
            while clock.seconds + 1e-9 >= c.iv {
                clock.seconds -= c.iv;
                count += 1;
            }
            let next = clock.reaches(dt, c.iv);
            for _ in 0..count {
                b.gain_skill_points(i, c.sp, SpSource::Talent, SpGainOptions::default());
            }
            return next;
        }
        ON_CHANGE
    });
    h.on_skill_open.on_owned(j, 0, false, |b, j, _| {
        if b.hook_owner() != Some(j) {
            return;
        }
        aim(b, j)
    });
    h.on_skill_spell.on_owned(j, 0, false, |b, j, _| {
        if b.hook_owner() != Some(j) {
            return;
        }
        shoot(b, j)
    });
    h.on_attack_buffs.on_owned(j, 0, false, |b, j, t, _| {
        if b.hook_owner() != Some(j) {
            return;
        }
        if let Some(c) = b.actors()[j].unit_config::<Cannon>() {
            if b.actors()[t].alive {
                b.push_enemy(j, t, c.force, PushDirection::Facing, false);
            }
        }
    });
}
