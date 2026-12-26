//! A timer and a cast for each of an enemy's skills, by skill key: the one place that runs them.
//!
//! Every skill has its own cooldown timer. It runs slower while the enemy is slowed, holds while the
//! skill's own cast runs, and restarts in full when that cast ends, finished or interrupted
//! (SkillCast::interrupted: death, hiding, a stun, sleep, freeze or levitation, a push or pull, a later
//! palsy; silence does not interrupt). Another skill's cast leaves it running. A skill under one of the
//! enemy's modes stands still while the enemy is in another mode (tick_mode_skill). The enemy still
//! casts one thing at a time: a cast stands it still (Actor::hold_turns) and the engine picks no attack
//! meanwhile.
//!
//! A skill can go when its timer is out (skill_timer_out / skill_ready) and can_cast_skill holds (stun,
//! silence, birth). A skill that spends SP adds the SP check on top (skill_sp::SpSkill::available).
use super::*;

#[derive(Debug, Default)]
struct Slots(Vec<Slot>);

#[derive(Debug)]
struct Slot {
    key: &'static str,
    /// The cooldown left; infinite while the skill casts.
    left: f64,
    /// Casts of this skill begun so far.
    serial: u64,
    cast: Option<SkillCast>,
    /// Whether the last cast was interrupted.
    interrupted: bool,
    /// Buffs the enemy holds during the cast, gone as it ends.
    buffs: Vec<String>,
    /// For a skill under one of the enemy's modes (tick_mode_skill): whether the enemy was in that mode last tick,
    /// and whether it has left it since birth.
    was_in_mode: bool,
    detached: bool,
}

fn slot<'a>(a: &'a mut Actor, key: &'static str, initial: f64) -> &'a mut Slot {
    let slots = &mut a.content_mut().get_or_default::<Slots>().0;
    let k = match slots.iter().position(|s| s.key == key) {
        Some(k) => k,
        None => {
            slots.push(Slot {
                key,
                left: initial,
                serial: 0,
                cast: None,
                interrupted: false,
                buffs: Vec::new(),
                was_in_mode: false,
                detached: false,
            });
            slots.len() - 1
        }
    };
    &mut slots[k]
}

fn find<'a>(a: &'a Actor, key: &str) -> Option<&'a Slot> {
    a.content().get::<Slots>()?.0.iter().find(|s| s.key == key)
}

/// End skill `key`'s cast now: its full cooldown starts (plus `carry`, the part of the tick past a finished cast's
/// end), the buffs it held go, and an interrupted cast stops standing the enemy.
fn end_cast(a: &mut Actor, key: &'static str, carry: f64, interrupted: bool) {
    let s = slot(a, key, 0.);
    let Some(cast) = s.cast.take() else { return };
    s.interrupted = interrupted;
    s.left = cast.cooldown + carry;
    let buffs = std::mem::take(&mut s.buffs);
    for buff in buffs {
        a.remove(&buff);
    }
    if interrupted {
        a.set_held_turns(0);
    }
    if let Some(wait_first) = cast.reset_main {
        a.restart_attack(wait_first);
    }
}

/// Run skill `key`'s timer for this tick, starting it at `initial` the first time, and end its cast when the cast is
/// over or interrupted (SkillCast::interrupted). Whether the skill is ready: its timer out and no cast of it running.
pub(super) fn tick_skill(a: &mut Actor, key: &'static str, initial: f64) -> bool {
    let (dt, rate) = (a.dt(), slow_down(a));
    slot(a, key, initial);
    let interrupted = find(a, key)
        .and_then(|s| s.cast.as_ref())
        .map(|cast| cast.interrupted(a));
    let s = slot(a, key, initial);
    match (s.cast.as_mut(), interrupted) {
        (Some(_), Some(true)) => end_cast(a, key, 0., true),
        (Some(cast), _) => {
            cast.left -= dt;
            let left = cast.left;
            if left <= 1e-9 {
                end_cast(a, key, left, false);
            }
        }
        (None, _) => {
            s.left -= dt * rate;
            return s.left <= 1e-9;
        }
    }
    false
}

/// `tick_skill` for a skill under one of the enemy's modes; `in_mode` says whether that mode is the
/// current one. Leaving the mode interrupts a cast in progress, which leaves the timer at its full
/// cooldown, and the timer stands still until the mode returns. With `check_parent_active` the skill
/// ticks only in its mode; without it, it also ticks from birth until the mode is first left. Either
/// way it casts only in its mode.
pub(super) fn tick_mode_skill(
    a: &mut Actor,
    key: &'static str,
    initial: f64,
    in_mode: bool,
    check_parent_active: bool,
) -> bool {
    let s = slot(a, key, initial);
    let leaving = s.was_in_mode && !in_mode;
    s.was_in_mode = in_mode;
    s.detached |= leaving;
    let ticking = in_mode || !(check_parent_active || s.detached);
    if leaving {
        detach_skill(a, key);
    }
    ticking && tick_skill(a, key, initial) && in_mode
}

/// Skill `key`'s timer, if it has started.
pub(super) fn skill_timer(a: &Actor, key: &str) -> Option<f64> {
    find(a, key).map(|s| s.left)
}

/// Set skill `key`'s timer (a timer the kit starts or swaps itself).
pub(super) fn set_skill_timer(a: &mut Actor, key: &'static str, left: f64) {
    slot(a, key, left).left = left;
}

/// Whether skill `key`'s timer has run out: the timer tick_skill runs, or `initial` (its initCooldown) before the
/// first tick. A cast in progress holds the timer at infinity.
pub(super) fn skill_timer_out(a: &Actor, key: &str, initial: f64) -> bool {
    skill_timer(a, key).unwrap_or(initial) <= 1e-9
}

/// Whether skill `key`'s timer is out and no cast of it runs, as of its last `tick_skill`.
pub(super) fn skill_ready(a: &Actor, key: &str) -> bool {
    find(a, key).is_some_and(|s| s.cast.is_none() && s.left <= 1e-9)
}

/// Whether a cast of skill `key` is in progress.
pub(super) fn skill_casting(a: &Actor, key: &str) -> bool {
    find(a, key).is_some_and(|s| s.cast.is_some())
}

/// Whether some cast of the enemy runs and has not been interrupted.
pub(super) fn any_cast_running(a: &Actor) -> bool {
    a.content().get::<Slots>().is_some_and(|s| {
        s.0.iter()
            .any(|s| s.cast.as_ref().is_some_and(|c| !c.interrupted(a)))
    })
}

/// Begin a cast of skill `key` lasting `cast` seconds (Cast::seconds) now, with `cooldown` to follow its end. The
/// enemy stands for it (cast_turns), in its ATTACK or COMBAT state, until an interrupt or two turns after a kit-ended
/// cast ends.
pub(super) fn begin_skill(a: &mut Actor, key: &'static str, cooldown: f64, cast: f64) {
    begin_skill_cast(a, key, cooldown, cast, false);
}

/// `begin_skill`, optionally with stun immunity: a plain stun then neither interrupts the cast nor
/// lands meanwhile (stun_immune_cast).
pub(super) fn begin_skill_cast(
    a: &mut Actor,
    key: &'static str,
    cooldown: f64,
    cast: f64,
    stun_immune: bool,
) {
    let unbalance_until = a.unbalance_until();
    let palsying_until = a.palsying_until();
    if stun_immune {
        a.set_held_turns_through_stun(cast_turns(a.frame(), cast));
    } else {
        a.set_held_turns(cast_turns(a.frame(), cast));
    }
    let s = slot(a, key, 0.);
    s.serial += 1;
    s.interrupted = false;
    s.buffs.clear();
    if cast <= 1e-9 {
        s.cast = None;
        s.left = cooldown.max(CLIP_FRAME);
        return;
    }
    s.cast = Some(SkillCast {
        left: cast,
        cooldown: cooldown.max(CLIP_FRAME),
        reset_main: None,
        unbalance_until,
        palsying_until,
        stun_immune,
    });
    s.left = f64::INFINITY;
}

/// Restarts the main attack's cooldown when the cast just begun ends, finished or interrupted
/// (Actor::restart_attack takes `wait_first`). An instant cast has ended already.
pub(super) fn reset_main_attack_at_cast_end(a: &mut Actor, key: &'static str, wait_first: bool) {
    match slot(a, key, 0.).cast.as_mut() {
        Some(cast) => cast.reset_main = Some(wait_first),
        None => a.restart_attack(wait_first),
    }
}

/// End skill `key`'s cast now, for a cast whose end the kit decides (begun with an infinite length): the full
/// cooldown starts and the enemy is released as after any finished cast.
pub(super) fn finish_skill_cast(a: &mut Actor, key: &'static str) {
    let s = slot(a, key, 0.);
    if let Some(cast) = s.cast.take() {
        s.interrupted = false;
        s.left = cast.cooldown;
        a.set_held_turns(cast_turns(a.frame(), 0.));
        if let Some(wait_first) = cast.reset_main {
            a.restart_attack(wait_first);
        }
    }
}

/// Skill `key` is removed or its cast stopped from outside: a cast in progress is interrupted and its
/// timer stays at the full cooldown.
pub(super) fn detach_skill(a: &mut Actor, key: &'static str) {
    end_cast(a, key, 0., true);
}

/// Interrupts whatever the enemy casts now: the cast's later effects never come and its skill's full
/// cooldown starts.
pub(super) fn interrupt_casts(a: &mut Actor) {
    a.interrupt_swing();
    let keys: Vec<&'static str> = a.content().get::<Slots>().map_or_else(Vec::new, |s| {
        s.0.iter()
            .filter(|s| s.cast.is_some())
            .map(|s| s.key)
            .collect()
    });
    for key in keys {
        end_cast(a, key, 0., true);
    }
}

/// Another mode, which also ends the skill the enemy casts now.
pub(super) fn switch_mode(a: &mut Actor, mode: usize) {
    if a.enemy_mode() != mode {
        interrupt_casts(a);
        a.switch_enemy_mode(mode);
    }
}

/// Hold `buff` on the enemy for the cast of skill `key` just begun: it goes as the cast ends,
/// finished or interrupted.
pub(super) fn hold_during_cast(a: &mut Actor, key: &'static str, mut buff: Buff) {
    let name = buff.key.clone();
    buff.persist = true;
    a.put(buff);
    slot(a, key, 0.).buffs.push(name);
}

/// The casts of skill `key` begun so far: names the latest one.
pub(super) fn cast_serial(a: &Actor, key: &str) -> u64 {
    find(a, key).map_or(0, |s| s.serial)
}

/// Whether cast `serial` of skill `key` is still its latest and has not been interrupted (it may have finished).
pub(super) fn cast_live(a: &Actor, key: &str, serial: u64) -> bool {
    find(a, key).is_some_and(|s| {
        s.serial == serial
            && match &s.cast {
                Some(cast) => !cast.interrupted(a),
                None => !s.interrupted,
            }
    })
}

/// Whether cast `serial` of skill `key` is still running: its latest, not yet over and not interrupted.
pub(super) fn cast_running(a: &Actor, key: &str, serial: u64) -> bool {
    find(a, key).is_some_and(|s| {
        s.serial == serial && s.cast.as_ref().is_some_and(|cast| !cast.interrupted(a))
    })
}

/// Whether a stun-immune cast is running; a plain stun is refused meanwhile.
pub(super) fn stun_immune_cast(a: &Actor) -> bool {
    a.content().get::<Slots>().is_some_and(|s| {
        s.0.iter().any(|s| {
            s.cast
                .as_ref()
                .is_some_and(|c| c.stun_immune && !c.interrupted(a))
        })
    })
}

/// Runs `effect` `delay` seconds into the cast of skill `key` the enemy has just begun, unless that
/// cast is interrupted first. Effects still to come are then lost, while those already done stay.
pub(super) fn on_skill_event(
    battle: &mut Battle,
    source: usize,
    key: &'static str,
    delay: f64,
    effect: impl FnOnce(&mut Battle) + 'static,
) {
    let serial = cast_serial(&battle.actors()[source], key);
    battle.after_effect(delay, false, move |b| {
        if cast_live(&b.actors()[source], key, serial) {
            effect(b);
        }
    });
}
