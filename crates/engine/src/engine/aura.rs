//! Range auras: the bookkeeping every aura kit shares.
//!
//! An aura keeps one instance of its effect on each target its range covers. The target's own clock
//! starts when it enters: a damage aura fires at once or after a first delay, then every interval. A
//! target that leaves, or becomes untargetable, invulnerable, asleep or invisible, loses it.
//!
//! - `Actor::is_target_free` and `Battle::aura_enemies_in_range`: who an aura covers.
//! - `Battle::pulse_aura`: per (emitter, target) clocks. Entering starts a clock, leaving forgets it,
//!   so a target that comes back starts afresh; the aura off forgets them all.
//! - `Battle::lease_aura`: a buff held on each target while it qualifies and removed when it stops,
//!   within an override group (`Buff::override_group`) when the buff is one state whoever gives it,
//!   else one instance per source.
//!
//! Stacking the same buff from several sources: some buffs count once per source (`lease_aura` without
//! a group), for the others only the strongest one counts (`lease_strongest`).
//!
//! Override groups: 失重 from 安洁莉娜 S3, 霍尔海雅 and 予愿安洁莉娜 is one state on a unit whoever gives it. Each
//! source keeps its own key; the group names the state and `override_holder` finds who holds it. A
//! source only adds while nobody holds the state and only removes its own.
use super::*;
use std::collections::BTreeMap;

/// The override group of 失重: one state on a unit, whoever gives it.
pub const MASS_LOSS: &str = "mass_loss";

/// The clock of one emitter's pulses on one target: the first `first` seconds after the target enters, then every
/// `interval`.
#[derive(Clone, Copy, Debug)]
pub struct AuraClock {
    pub first: f64,
    pub interval: f64,
}

/// Next pulse time of each (emitter, target) pair, per aura of an owner.
#[derive(Debug, Default)]
struct AuraClocks(BTreeMap<&'static str, BTreeMap<(usize, usize), f64>>);

impl Actor {
    /// Out of reach of target selection: untargetable, invulnerable (a sleeper too) or invisible.
    pub fn is_target_free(&self) -> bool {
        self.flag(Flag::Untargetable)
            || self.flag(Flag::Invulnerable)
            || self.flag(Flag::Sleep)
            || self.stealthed()
    }
}

impl Buff {
    /// This buff as the override group's state on its bearer (see the module notes).
    pub fn in_group(mut self, group: &'static str) -> Self {
        self.override_group = Some(group);
        self
    }
}

impl Battle {
    /// Living, shown enemies whose body is in `emitter`'s current range, in actor order; with
    /// `skip_target_free` the target-free ones are left out.
    pub fn aura_enemies_in_range(&self, emitter: usize, skip_target_free: bool) -> Vec<usize> {
        self.field_foes()
            .filter(|&(j, e)| {
                !e.hidden
                    && !(skip_target_free && e.is_target_free())
                    && self.in_current_range(emitter, j)
            })
            .map(|(j, _)| j)
            .collect()
    }

    /// One frame of `owner`'s pulsing aura `key`. `inside` is this frame's (emitter, target) pairs in effect order, or
    /// None while the aura is off (every clock is forgotten). A pair new this frame starts its clock: due
    /// `clock(emitter).first` after now, then every `interval`; a pair no longer inside forgets its clock. Returns the
    /// pairs due now, in `inside` order. The caller applies their effects after this returns.
    pub fn pulse_aura(
        &mut self,
        owner: usize,
        key: &'static str,
        now: f64,
        inside: Option<&[(usize, usize)]>,
        clock: impl Fn(usize) -> AuraClock,
    ) -> Vec<(usize, usize)> {
        let clocks = self.actors[owner]
            .content_mut()
            .get_or_default::<AuraClocks>();
        let Some(inside) = inside else {
            clocks.0.remove(key);
            return Vec::new();
        };
        let mine = clocks.0.entry(key).or_default();
        mine.retain(|pair, _| inside.contains(pair));
        let mut due = Vec::new();
        for &pair in inside {
            let c = clock(pair.0);
            let next = mine.entry(pair).or_insert(now + c.first);
            if now + 1e-9 >= *next {
                *next += c.interval;
                due.push(pair);
            }
        }
        due
    }

    /// The (key, source) of the buff holding override group `group` on `j`, if any.
    pub fn override_holder(&self, j: usize, group: &str) -> Option<(&str, Option<usize>)> {
        self.actors[j]
            .buffs
            .iter()
            .find(|b| b.override_group == Some(group))
            .map(|b| (b.key.as_str(), b.source))
    }

    /// One frame of an aura that holds `make()` (key `key`) on each target of `candidates` (in order) for
    /// as long as `wants(target)`. With an override `group`, a target that wants it gets it when nobody
    /// holds the group, and one that no longer wants it loses it if it is this aura's (`key`, and `source`
    /// when given). Without one, each source holds its own instance next to the others'.
    pub fn lease_aura(
        &mut self,
        candidates: impl IntoIterator<Item = usize>,
        key: &str,
        group: Option<&'static str>,
        source: Option<usize>,
        wants: impl Fn(&Battle, usize) -> bool,
        make: impl Fn() -> Buff,
    ) {
        for j in candidates {
            let want = wants(self, j);
            let Some(group) = group else {
                let mine = self.actors[j]
                    .buffs
                    .iter()
                    .find(|b| b.key == key && b.source == source)
                    .map(|b| b.seq);
                match mine {
                    None if want => {
                        let mut buff = make();
                        buff.independent_limit = Some(usize::MAX);
                        self.actors[j].put(buff);
                    }
                    Some(seq) if !want => self.actors[j].remove_by_seq(seq),
                    _ => {}
                }
                continue;
            };
            let holder = self.override_holder(j, group).map(|(k, s)| (k == key, s));
            let mine = holder.is_some_and(|(k, s)| k && source.is_none_or(|o| s == Some(o)));
            if want && holder.is_none() {
                self.actors[j].put(make().in_group(group));
            } else if !want && mine {
                self.actors[j].remove(key);
            }
        }
    }

    /// One frame of a strongest-wins aura (one override key, automatic priority): each target of `candidates` that
    /// `wants` it holds `source`'s grant of `value` under `key` (`apply_strongest` with no end) and loses it when it
    /// stops wanting it (`withdraw_strongest`, the next strongest grant taking over). `mods(target)` are the grant's
    /// stat modifiers.
    pub fn lease_strongest(
        &mut self,
        candidates: impl IntoIterator<Item = usize>,
        key: &str,
        source: usize,
        value: f64,
        wants: impl Fn(&Battle, usize) -> bool,
        mods: impl Fn(&Battle, usize) -> Value,
    ) {
        for j in candidates {
            let want = wants(self, j);
            let granted = self.actors[j]
                .buffs
                .iter()
                .any(|b| b.key == key && b.grants_from(source));
            if want && !granted {
                let m = mods(self, j);
                self.apply_strongest(j, key, f64::INFINITY, value, m, Some(source));
            } else if !want && granted {
                self.withdraw_strongest(j, key, source);
            }
        }
    }

    /// `lease_strongest` for a valued status held through `apply_status` (Fragile, Slow, ...): `source`'s grant of
    /// `value` with no end from the frame a target of `candidates` `wants` it, withdrawn the frame it stops.
    pub fn lease_status(
        &mut self,
        candidates: impl IntoIterator<Item = usize>,
        status: Status,
        source: usize,
        value: f64,
        wants: impl Fn(&Battle, usize) -> bool,
    ) {
        let key = status.key();
        for j in candidates {
            let want = wants(self, j);
            let granted = self.actors[j]
                .buffs
                .iter()
                .any(|b| b.key == key && b.grants_from(source));
            if want && !granted {
                let mut event = StatusEvent::new(status, f64::INFINITY);
                event.value = Some(value);
                self.apply_status(Some(source), j, event);
            } else if !want && granted {
                self.withdraw_strongest(j, key, source);
            }
        }
    }

    /// One frame of an aura holding a status kept as one buff by key with the longest remaining time
    /// (Sluggish, Silence, ...). Each target of `candidates` that `wants` it gets the status from `owner`
    /// on entering (`apply_status`, so its hooks run once) and has it kept at least `LEASE_HOLD` from then
    /// on. On the frame it stops wanting it the status goes, unless another grant keeps it longer than the
    /// lease does.
    pub fn lease_timed_status(
        &mut self,
        owner: usize,
        candidates: impl IntoIterator<Item = usize>,
        status: Status,
        wants: impl Fn(&Battle, usize) -> bool,
    ) {
        let key = status.key();
        let mut held = std::mem::take(
            &mut self.actors[owner]
                .content_mut()
                .get_or_default::<StatusLeases>()
                .0,
        );
        let mine = held.entry(key).or_default();
        for j in candidates {
            let want = wants(self, j);
            let at = self.actors[j].buffs.iter().position(|b| b.key == key);
            if want {
                match at {
                    Some(at) if mine.contains(&j) => {
                        let buff = &mut self.actors[j].fields.buffs[at];
                        buff.left = buff.left.max(LEASE_HOLD);
                    }
                    _ => {
                        if self.status(owner, j, status, LEASE_HOLD) && !mine.contains(&j) {
                            mine.push(j);
                        }
                    }
                }
            } else if let Some(k) = mine.iter().position(|&m| m == j) {
                mine.remove(k);
                if let Some(at) = at
                    && self.actors[j].buffs[at].left <= LEASE_HOLD + 1e-9
                {
                    let seq = self.actors[j].buffs[at].seq;
                    self.actors[j].remove_by_seq(seq);
                }
            }
        }
        self.actors[owner]
            .content_mut()
            .get_or_default::<StatusLeases>()
            .0 = held;
    }
}

/// What `lease_timed_status` keeps the leased status at, from frame to frame: one frame more than a frame.
pub const LEASE_HOLD: f64 = 2. * DT;

/// The targets an owner's `lease_timed_status` holds, per status key.
#[derive(Debug, Default)]
struct StatusLeases(BTreeMap<&'static str, Vec<usize>>);
