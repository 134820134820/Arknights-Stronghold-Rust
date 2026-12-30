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
//! - `Battle::lease_strongest` and its forms `lease_on` (a target list) and `lease_protect`, `Battle::hold_own` (a buff
//!   on the unit itself), `Battle::lease_status`, `Battle::lease_timed_status`: the same for buffs of which one source counts and
//!   for statuses.
//! - `Battle::hold_aura_on` / `hold_block_aura_on`, and `hold_aura` / `hold_block_aura` of every frame: when a kit runs
//!   its leases. Every buff that lasts exactly as long as a condition holds (in range, blocking, blocked, the source up,
//!   the skill on) is a lease run from here.
//!
//! How one effect from several sources stacks. Either every source's buff counts (`lease_aura` without a group),
//! or the buffs share a queue of which only the first unfinished one counts, ranked by `Grant`
//! (`lease_strongest`).
//!
//! Override groups: 失重 from 安洁莉娜 S3, 霍尔海雅 and 予愿安洁莉娜 is one state on a unit whoever gives it. Each
//! source keeps its own key; the group names the state and `override_holder` finds who holds it. A
//! source only adds while nobody holds the state and only removes its own.
use super::*;
use super::attributes::key_bit;
use super::hooks::{ON_CHANGE, Watch};
use std::collections::BTreeMap;

/// The override group of 失重: one state on a unit, whoever gives it.
pub const MASS_LOSS: &str = "mass_loss";

pub const DEATH_IN_RANGE: &str = "death_in_range";

/// The aura of whom a unit's trait marks in front of it (`UnitProfile::front_scale`).
pub const FRONT: &str = "front";

#[derive(Debug, Default)]
struct AuraMembers(BTreeMap<&'static str, (u32, Vec<Deployment>)>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Deployment(pub(super) usize, pub(super) u32);

impl Deployment {
    pub fn live(self, b: &Battle) -> Option<usize> {
        let a = &b.actors[self.0];
        (a.alive && a.deployment() == self.1).then_some(self.0)
    }
}

impl Battle {
    pub fn deployed_ref(&self, i: usize) -> Deployment {
        Deployment(i, self.actors[i].deployment())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Contact {
    source: Option<(u32, Deployment)>,
    target: Deployment,
}

/// The clocks of each aura of an owner.
#[derive(Debug, Default)]
struct AuraClocks(BTreeMap<&'static str, ContactClocks>);

/// Store pulse times by emitter and target. Independent effects keep their own clocks.
#[derive(Debug, Default)]
pub struct ContactClocks(BTreeMap<Contact, Pulse>);

impl ContactClocks {
    pub fn due(&mut self, b: &Battle, targets: &[usize], clock: Cadence) -> Vec<usize> {
        self.run(b.dt(), b.time(), targets.iter().map(|&j| Contact { source: None, target: b.deployed_ref(j) }), |_| clock, None)
            .into_iter().map(|(_, j)| j).collect()
    }

    fn run(
        &mut self,
        dt: f64,
        now: f64,
        inside: impl Iterator<Item = Contact> + Clone,
        clock: impl Fn(usize) -> Cadence,
        state: Option<Revision>,
    ) -> Vec<(usize, usize)> {
        self.0.retain(|pair, _| inside.clone().any(|p| p == *pair));
        let mut due = Vec::new();
        for pair in inside {
            let emitter = pair.source.map_or(pair.target.0, |(_, e)| e.0);
            let c = clock(emitter);
            let pulse = self.0.entry(pair).or_insert(Pulse { next: now + c.delay(), seen: None, value: None });
            // The pulses slept through.
            while state.is_some() && pulse.next <= now - dt + 1e-9 {
                pulse.next += c.interval;
            }
            if now + 1e-9 >= pulse.next {
                pulse.next += c.interval;
                pulse.seen = state;
                due.push((emitter, pair.target.0));
            }
        }
        due
    }
}

#[derive(Clone, Copy, Debug)]
struct Pulse {
    next: f64,
    /// What `sample_aura`'s caller read at the last pulse.
    seen: Option<Revision>,
    value: Option<f64>,
}

impl Actor {
    /// Switching modes clears the attached auras and restarts their clocks.
    pub(super) fn detach_mode_auras(&mut self) {
        let Some(keys) = self.unit_content().map(|c| c.mode_auras).filter(|keys| !keys.is_empty()) else {
            return;
        };
        if let Some(members) = self.content_mut().get_mut::<AuraMembers>() {
            for key in keys {
                members.0.remove(key);
            }
            self.buff_seq.bump(self.is_enemy());
        }
        if let Some(clocks) = self.content_mut().get_mut::<AuraClocks>() {
            clocks.0.retain(|key, _| !keys.contains(key));
        }
    }

    pub fn is_target_free(&self) -> bool {
        self.flag(Flag::Untargetable)
            || self.flag(Flag::Invulnerable)
            || self.flag(Flag::Sleep)
            || self.stealthed()
    }
}

/// One source's share of a buff only one of whose sources counts at a time, and its place in the queue: the
/// higher priority, of equal ones the one given first. The priority is the sum of the buff's additions and
/// multipliers, signed, or a value the effect names, by its size. Scalers of a final value do not count: a buff
/// of nothing else has priority 0 and the first one stays.
#[derive(Clone, Copy, Debug)]
pub struct Grant {
    pub value: f64,
    pub(super) priority: i32,
}

impl Grant {
    /// `value` ranked by `sum`.
    pub fn ranked(value: f64, sum: f64) -> Self {
        Self { value, priority: (1000. * sum).round_ties_even() as i32 }
    }

    /// A buff with nothing to rank it by: the first one stays.
    pub fn unranked(value: f64) -> Self {
        Self::ranked(value, 0.)
    }
}

/// `value` ranks itself: an addition or multiplier with its sign, or the size of a value the effect names.
impl From<f64> for Grant {
    fn from(value: f64) -> Self {
        Self::ranked(value, value)
    }
}

impl Buff {
    /// This buff as the override group's state on its bearer (see the module notes).
    pub fn in_group(mut self, group: &'static str) -> Self {
        self.override_group = Some(group);
        self
    }

    /// This buff with the number its effect works with.
    pub fn valued(mut self, value: f64) -> Self {
        self.value = Some(value);
        self
    }
}

impl Battle {
    /// A number that changes whenever something auras depend on does (see `presence`): who is up, shown, casting or
    /// blocked, the tiles everyone stands on, the ranges, the buffs, and whether a unit has element injury. While it
    /// stays the same, what was worked out from those is still right.
    #[inline]
    pub fn revision(&self) -> Revision {
        Revision(self.buff_seq.revision())
    }

    /// Whether what a kit worked out at `seen`, a `revision` or an `ally_revision`, still holds at `current`. The
    /// only way to compare two of them, so that an audited battle can say no and show what the kit forgot.
    #[inline]
    pub fn unmoved(&self, seen: Option<Revision>, current: Revision) -> bool {
        seen.is_some_and(|seen| self.buff_seq.unmoved(seen.0, current.0))
    }

    /// Whether to check this battle for work wrongly skipped: if so, every listener runs in every frame, whatever is
    /// otherwise kept while nobody moved is worked out anew, and a listener that does something in a frame it would have
    /// slept through is a fault naming it. The battle must come out exactly as an ordinary one; the season tests of
    /// `simcore-live` compare the two over everything the season has. Battles of debug builds start with it on, those of release builds off.
    pub fn audit(&mut self, on: bool) {
        self.buff_seq.audited.set(on);
    }

    /// `revision` for what depends on allies alone.
    #[inline]
    pub fn ally_revision(&self) -> Revision {
        Revision(self.buff_seq.allies())
    }

    /// Return aura members in actor order. Check `admits` only on entry. Refresh each frame, including while the aura is off.
    pub fn aura_members(
        &mut self,
        owner: usize,
        name: &'static str,
        inside: impl Fn(&Battle, usize) -> bool,
        admits: impl Fn(&Battle, usize) -> bool,
    ) -> Vec<usize> {
        let seq = self.actors[owner].deployment();
        let before = self.actors[owner].content.get::<AuraMembers>()
            .and_then(|m| m.0.get(name))
            .filter(|(generation, _)| *generation == seq)
            .map_or(&[][..], |(_, members)| members.as_slice());
        let now: Vec<_> = (0..self.actors.len())
            .filter(|&j| inside(self, j) && (before.contains(&self.deployed_ref(j)) || admits(self, j)))
            .collect();
        if !now.iter().map(|&j| self.deployed_ref(j)).eq(before.iter().copied()) {
            let members = now.iter().map(|&j| self.deployed_ref(j)).collect();
            self.actors[owner].content_mut().get_or_default::<AuraMembers>().0.insert(name, (seq, members));
        }
        now
    }

    /// Whether `owner`'s aura `name` covers `j`, as `aura_members` last found it. It covers nobody from the moment
    /// `owner` has gone.
    pub fn in_aura(&self, owner: usize, name: &str, j: usize) -> bool {
        let a = &self.actors[owner];
        if !a.alive || a.hidden {
            return false;
        }
        let members = self.actors[owner].content.get::<AuraMembers>().and_then(|m| m.0.get(name));
        members.is_some_and(|(generation, m)| *generation == a.deployment() && m.contains(&self.deployed_ref(j)))
    }

    /// `aura_members` for the enemies in `owner`'s current range, while the aura is `on`.
    pub fn aura_foes(
        &mut self,
        owner: usize,
        name: &'static str,
        on: bool,
        admits: impl Fn(&Actor) -> bool,
    ) -> Vec<usize> {
        self.aura_members(
            owner,
            name,
            |b, j| {
                let e = &b.actors[j];
                on && e.is_enemy() && e.alive && !e.hidden && b.in_current_range(owner, j)
            },
            |b, j| admits(&b.actors[j]),
        )
    }

    /// Include the owner and visible allies in reach. Skip devices and isolated allies.
    pub fn aura_allies(
        &mut self,
        owner: usize,
        name: &'static str,
        on: bool,
        reaches: impl Fn(&Battle, usize) -> bool,
    ) -> Vec<usize> {
        self.aura_members(
            owner,
            name,
            |b, j| {
                let a = &b.actors[j];
                on && !a.is_enemy() && a.alive && !a.hidden && !a.device && reaches(b, j)
            },
            |b, j| j == owner || !b.actors[j].is_isolated(),
        )
    }

    /// One frame of `owner`'s pulsing aura `key`. `inside` is this frame's (emitter, target) pairs in effect order, or
    /// None while the aura is off (every clock is forgotten). A pair new this frame starts its clock: due
    /// pairs due now, in `inside` order. The caller applies their effects after this returns.
    pub fn pulse_aura(
        &mut self,
        owner: usize,
        key: &'static str,
        now: f64,
        inside: Option<&[(usize, usize)]>,
        clock: impl Fn(usize) -> Cadence,
    ) -> Vec<(usize, usize)> {
        self.pulse(owner, key, now, inside.unwrap_or_default().iter().copied(), clock, None)
    }

    pub fn pulse_targets(
        &mut self, owner: usize, key: &'static str, now: f64, targets: &[usize], clock: Cadence,
    ) -> Vec<usize> {
        self.pulse(owner, key, now, targets.iter().map(|&j| (owner, j)), |_| clock, None)
            .into_iter().map(|(_, j)| j).collect()
    }

    pub fn stop_pulses(&mut self, owner: usize, key: &str) {
        if let Some(clocks) = self.actors[owner].content_mut().get_mut::<AuraClocks>() {
            clocks.0.remove(key);
        }
    }

    /// When the first clock of `owner`'s aura `key` is due again (for `hold_timed_aura`).
    pub fn next_pulse(&self, owner: usize, key: &str) -> f64 {
        self.pulse_clocks(owner, key).map(|(_, p)| p.next).fold(ON_CHANGE, f64::min)
    }

    /// `pulse_aura` for pulses that only read what `state` numbers and hold what follows from it: a pulse in the same
    /// state (`revision`) as the pair's last one changes nothing and may be slept through. Also returns when the first
    /// pair whose last pulse was in another state is due.
    pub fn sample_aura(
        &mut self,
        owner: usize,
        key: &'static str,
        targets: &[usize],
        clock: Cadence,
        mut sample: impl FnMut(&mut Battle, usize) -> f64,
    ) -> (BTreeMap<usize, f64>, f64) {
        let state = self.revision();
        let pairs = targets.iter().map(|&j| (owner, j));
        let due = self.pulse(owner, key, self.time(), pairs, |_| clock, Some(state));
        for (_, j) in due {
            let contact = self.aura_contact(owner, owner, j);
            let value = sample(self, j);
            if let Some(pulse) = self.actors[owner].content_mut().get_mut::<AuraClocks>()
                .and_then(|clocks| clocks.0.get_mut(key))
                .and_then(|active| active.0.get_mut(&contact))
            {
                pulse.value = Some(value);
            }
        }
        let mut next = ON_CHANGE;
        let mut held = BTreeMap::new();
        for (j, pulse) in self.pulse_clocks(owner, key) {
            if !self.unmoved(pulse.seen, state) {
                next = next.min(pulse.next);
            }
            if let Some(value) = pulse.value {
                held.insert(j, value);
            }
        }
        (held, next)
    }

    fn aura_contact(&self, owner: usize, source: usize, target: usize) -> Contact {
        Contact {
            source: Some((self.actors[owner].deployment(), self.deployed_ref(source))),
            target: self.deployed_ref(target),
        }
    }

    fn pulse_clocks(&self, owner: usize, key: &str) -> impl Iterator<Item = (usize, &Pulse)> {
        let clocks = self.actors[owner].content.get::<AuraClocks>();
        clocks.and_then(|c| c.0.get(key)).into_iter().flat_map(|mine| &mine.0)
            .filter_map(move |(contact, pulse)| {
                let (generation, emitter) = contact.source?;
                (self.actors[owner].deployment() == generation
                    && self.deployed_ref(emitter.0) == emitter
                    && self.deployed_ref(contact.target.0) == contact.target).then_some((contact.target.0, pulse))
            })
    }

    fn pulse(
        &mut self,
        owner: usize,
        key: &'static str,
        now: f64,
        inside: impl Iterator<Item = (usize, usize)> + Clone,
        clock: impl Fn(usize) -> Cadence,
        state: Option<Revision>,
    ) -> Vec<(usize, usize)> {
        let dt = self.dt();
        let clocks = self.actors[owner]
            .content_mut()
            .get_or_default::<AuraClocks>();
        if inside.clone().next().is_none() {
            clocks.0.remove(key);
            return Vec::new();
        };
        let mut active = std::mem::take(clocks.0.entry(key).or_default());
        let contacts = inside.map(|(source, target)| self.aura_contact(owner, source, target));
        let due = active.run(dt, now, contacts, clock, state);
        self.actors[owner].content_mut().get_or_default::<AuraClocks>().0.insert(key, active);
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
                let a = &self.actors[j];
                let mine = a
                    .may_hold(key)
                    .then(|| a.buffs.iter().find(|b| b.key == key && b.source == source))
                    .flatten()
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

    /// Run `refresh` (the leases of `owner`'s auras) at the end of each frame. The frame's moves, blocks, deaths and
    /// skill ends are done by then, so an effect comes and goes on the frame its condition does. It still runs on the
    /// frame the owner goes down or leaves, with the owner not alive.
    ///
    /// Right whatever `refresh` reads, but it keeps every frame of the battle from being skipped: `hold_aura_on` is the
    /// one for a refresh whose reads are known.
    pub fn hold_aura(&mut self, owner: usize, refresh: impl Fn(&mut Battle) + 'static) {
        self.hooks_mut().on_tick.on_owned(owner, 0, false, move |b, _| refresh(b));
    }

    /// `hold_aura` that runs only in the frames in which something in `watch` has changed. `watch` has to name all that
    /// `refresh` reads: with a part left out the effect comes late or not at all, which only `Battle::audit` notices.
    #[track_caller]
    pub fn hold_aura_on(&mut self, owner: usize, watch: Watch, refresh: impl Fn(&mut Battle) + 'static) {
        self.hold_timed_aura(owner, watch, move |b, _| {
            refresh(b);
            ON_CHANGE
        });
    }

    /// `hold_aura_on` for a refresh that also depends on the clock: given the time, it returns when it has to run next
    /// if nothing it watches changes (`TickEvent::when`).
    #[track_caller]
    pub fn hold_timed_aura(&mut self, owner: usize, watch: Watch, refresh: impl Fn(&mut Battle, f64) -> f64 + 'static) {
        self.hooks_mut().on_tick.when(Some(owner), 0, watch, refresh);
    }

    /// `hold_aura` for an effect that depends on who blocks whom: it also runs the moment a block starts or
    /// ends, so the strikes of that very frame already meet the change.
    pub fn hold_block_aura(&mut self, owner: usize, refresh: impl Fn(&mut Battle) + 'static) {
        let refresh = self.on_block_change(owner, refresh);
        self.hold_aura(owner, move |b| refresh(b));
    }

    /// `hold_block_aura` that otherwise runs as `hold_aura_on` does.
    #[track_caller]
    pub fn hold_block_aura_on(&mut self, owner: usize, watch: Watch, refresh: impl Fn(&mut Battle) + 'static) {
        let refresh = self.on_block_change(owner, refresh);
        self.hold_aura_on(owner, watch, move |b| refresh(b));
    }

    fn on_block_change<F: Fn(&mut Battle) + 'static>(&mut self, owner: usize, refresh: F) -> Rc<F> {
        let refresh = Rc::new(refresh);
        let (blocked, freed) = (Rc::clone(&refresh), Rc::clone(&refresh));
        self.hooks_mut().on_blocked.on_owned(owner, 0, false, move |b, _, _| blocked(b));
        self.hooks_mut().on_unblocked.on_owned(owner, 0, false, move |b, _, _| freed(b));
        refresh
    }

    /// One frame of an aura of which one source counts (ranked by `Grant`): each target of
    /// `candidates` holds `source`'s grant of `value(target)` under `key` (`apply_strongest` with no end) while that is
    /// some, renewed when the value changes, and loses it on the frame it is none (`withdraw_strongest`, the next grant
    /// in the queue taking over). `mods(target, value)` are the grant's stat modifiers.
    pub fn lease_strongest_by<G: Into<Grant>>(
        &mut self,
        candidates: impl IntoIterator<Item = usize>,
        key: &str,
        source: usize,
        value: impl Fn(&Battle, usize) -> Option<G>,
        mods: impl Fn(&Battle, usize, f64) -> Value,
    ) {
        let bit = key_bit(key);
        for j in candidates {
            let want = value(self, j).map(Into::into);
            if want.is_none() && !self.actors[j].holds_any(bit) {
                continue;
            }
            if self.keep_grant(j, key, source, want) {
                continue;
            }
            if let Some(grant) = want {
                let m = mods(self, j, grant.value);
                self.apply_strongest(j, key, f64::INFINITY, grant, m, Some(source));
            }
        }
    }

    /// Whether `j` already has what `source` wants it to hold under `key`; a grant that is no longer wanted, or
    /// that the one wanted now does not outrank, is withdrawn (`apply_strongest` itself replaces an outranked one).
    fn keep_grant(&mut self, j: usize, key: &str, source: usize, want: Option<Grant>) -> bool {
        let held = self.actors[j].buff(key).and_then(|b| b.grant_from(source));
        let Some(held) = held else {
            return want.is_none();
        };
        if want.is_some_and(|g| (g.value - held.value).abs() <= 1e-12) {
            return true;
        }
        if want.is_none_or(|g| g.priority <= held.priority) {
            self.withdraw_strongest(j, key, source);
        }
        want.is_none()
    }

    /// `lease_strongest_by` with one value for every target that `wants` it.
    pub fn lease_strongest(
        &mut self,
        candidates: impl IntoIterator<Item = usize>,
        key: &str,
        source: usize,
        value: impl Into<Grant>,
        wants: impl Fn(&Battle, usize) -> bool,
        mods: impl Fn(&Battle, usize) -> Value,
    ) {
        let value = value.into();
        self.lease_strongest_by(candidates, key, source, |b, j| wants(b, j).then_some(value), |b, j, _| mods(b, j));
    }

    /// `lease_strongest_by` for 庇护: `source` shelters each target by `share(target)` of its physical and arts damage.
    pub fn lease_protect(
        &mut self,
        candidates: impl IntoIterator<Item = usize>,
        source: usize,
        share: impl Fn(&Battle, usize) -> Option<f64>,
    ) {
        self.lease_strongest_by(candidates, "protect", source, share, |_, _, v| {
            json!({"physTakenMul": 1. - v, "artsTakenMul": 1. - v})
        });
    }

    /// `lease_strongest` on exactly `targets`: every other unit loses `source`'s grant.
    pub fn lease_on(
        &mut self,
        targets: &[usize],
        key: &str,
        source: usize,
        value: impl Into<Grant>,
        mods: impl Fn() -> Value,
    ) {
        let all = 0..self.actors.len();
        self.lease_strongest(all, key, source, value, |_, j| targets.contains(&j), |_, _| mods());
    }

    /// A buff `i` carries itself under `key` for exactly as long as `mods` is some, renewed when they change.
    pub fn hold_own(&mut self, i: usize, key: &str, mods: Option<Value>) {
        self.hold_own_buff(i, key, mods.map(|mods| Buff::new(key, mods)));
    }

    /// Apply stat bonuses to a living unit according to its current blocking state.
    pub fn block_stats<const N: usize>(
        &mut self,
        i: usize,
        key: &'static str,
        grant: impl Fn(bool) -> Option<[(Attr, f64); N]> + 'static,
    ) {
        self.hold_block_aura_on(i, Watch::ANYONE, move |b| {
            let a = &b.actors[i];
            let stats = if a.is_alive() { grant(a.is_blocking()) } else { None };
            b.hold_stats(i, key, stats);
        });
    }

    /// `hold_own` for one or two numbers, compared without building the buff.
    pub fn hold_stats<const N: usize>(&mut self, i: usize, key: &str, stats: Option<[(Attr, f64); N]>) {
        let old = self.actors[i].buff(key);
        match stats {
            None if old.is_some() => self.actors[i].remove(key),
            Some(stats) if old.is_none_or(|b| !b.compiled.is(stats)) => {
                self.actors[i].put(Buff::stats(key, stats));
            }
            _ => {}
        }
    }

    /// `hold_own` for a buff with more to it than its modifiers (flags, `persist`).
    pub fn hold_own_buff(&mut self, i: usize, key: &str, buff: Option<Buff>) {
        let old = self.actors[i].buff(key);
        match buff {
            None if old.is_some() => {
                self.actors[i].remove(key);
            }
            Some(buff) if old.is_none_or(|b| b.mods() != buff.mods()) => {
                self.actors[i].put(buff);
            }
            _ => {}
        }
    }

    /// `lease_strongest_by` for a valued status held through `apply_status` (Fragile, Slow, ...): `source`'s grant of
    /// `event(target)` with no end from the frame it is some, withdrawn the frame it is none. `key` is the buff the
    /// events give: the status's own, or their `group`.
    pub fn lease_status_by(
        &mut self,
        candidates: impl IntoIterator<Item = usize>,
        key: &'static str,
        source: usize,
        event: impl Fn(&Battle, usize) -> Option<StatusEvent>,
    ) {
        let bit = key_bit(key);
        for j in candidates {
            let want = event(self, j);
            debug_assert!(want.as_ref().is_none_or(|e| e.group_key() == key));
            if want.is_none() && !self.actors[j].holds_any(bit) {
                continue;
            }
            let grant = want.as_ref().map(|e| e.grant(e.value.expect("a leased status carries its value")));
            if self.keep_grant(j, key, source, grant) {
                continue;
            }
            if let Some(event) = want {
                self.apply_status(Some(source), j, event);
            }
        }
    }

    /// `lease_status` on exactly `targets`: every other unit loses `source`'s grant.
    pub fn lease_status_on(&mut self, targets: &[usize], status: Status, source: usize, value: f64) {
        let all = 0..self.actors.len();
        self.lease_status(all, status, source, value, |_, j| targets.contains(&j));
    }

    /// The enemies `owner` blocks hold `status` at `value` for exactly as long as it blocks them.
    #[track_caller]
    pub fn hold_blockee_status(&mut self, owner: usize, status: Status, value: f64) {
        self.hold_block_aura_on(owner, Watch::ANYONE, move |b| {
            let all = 0..b.actors.len();
            b.lease_status(all, status, owner, value, |b, j| {
                b.actors[owner].alive && b.actors[j].alive && b.actors[j].blocker() == Some(owner)
            });
        });
    }

    /// `lease_status_by` with one value for every target that `wants` it.
    pub fn lease_status(
        &mut self,
        candidates: impl IntoIterator<Item = usize>,
        status: Status,
        source: usize,
        value: f64,
        wants: impl Fn(&Battle, usize) -> bool,
    ) {
        self.lease_status_by(candidates, status.key(), source, |b, j| {
            wants(b, j).then(|| {
                let mut event = StatusEvent::new(status, f64::INFINITY);
                event.value = Some(value);
                event
            })
        });
    }

    /// One frame of an aura holding a status the core keeps as one buff by key with the longest remaining time
    /// (Sluggish, Silence, ...). Each
    /// target of `candidates` that `wants` it gets the status from `owner` on entering (`apply_status`, so its hooks run
    /// once), and its time never runs below `lease_hold` from then on; on the frame the last lease lets go the status
    /// goes, unless another grant keeps it longer than the leases did.
    pub fn lease_timed_status(
        &mut self,
        owner: usize,
        candidates: impl IntoIterator<Item = usize>,
        status: Status,
        wants: impl Fn(&Battle, usize) -> bool,
    ) {
        self.lease_timed_event(owner, candidates, StatusEvent::new(status, 0.), wants);
    }

    /// `lease_timed_status` for a status with more to it than its name (Taunt's level); `event`'s own duration does not
    /// matter.
    pub fn lease_timed_event(
        &mut self,
        owner: usize,
        candidates: impl IntoIterator<Item = usize>,
        event: StatusEvent,
        wants: impl Fn(&Battle, usize) -> bool,
    ) {
        let mut leases = std::mem::take(self.actors[owner].content_mut().get_or_default::<StatusLeases>());
        self.update_status_leases(&mut leases, Some(owner), candidates, event, wants);
        *self.actors[owner].content_mut().get_or_default::<StatusLeases>() = leases;
    }

    pub fn update_status_leases(
        &mut self,
        leases: &mut StatusLeases,
        source: Option<usize>,
        candidates: impl IntoIterator<Item = usize>,
        mut event: StatusEvent,
        wants: impl Fn(&Battle, usize) -> bool,
    ) {
        let dt = self.dt();
        event.duration = lease_hold(dt);
        let key = event.status.key();
        let mine = leases.0.entry(key).or_default();
        for j in candidates {
            let want = wants(self, j);
            let held = mine.iter().position(|&(m, _)| m == j);
            let mut at = self.actors[j].buff_index(key);
            if want {
                // Another instance than the one held: it was lost, and maybe given again by someone else since.
                if held.is_none() || at.is_none() {
                    if !self.apply_status(source, j, event) {
                        continue;
                    }
                    at = self.actors[j].buff_index(key);
                }
                let Some(at) = at else { continue };
                let buff = &mut self.actors[j].fields.buffs[at];
                if held.is_none_or(|k| mine[k].1 != buff.seq) {
                    buff.leases += 1;
                    buff.left = buff.left.max(lease_hold(dt));
                    match held {
                        Some(k) => mine[k].1 = buff.seq,
                        None => mine.push((j, buff.seq)),
                    }
                }
            } else if let Some(k) = held {
                let (_, seq) = mine.remove(k);
                if let Some(at) = at
                    && self.actors[j].buffs[at].seq == seq
                {
                    let buff = &mut self.actors[j].fields.buffs[at];
                    buff.leases -= 1;
                    if buff.leases == 0 && buff.left <= lease_hold(self.dt()) + 1e-9 {
                        self.actors[j].remove_by_seq(seq);
                    }
                }
            }
        }
    }
}

/// What a status held by `lease_timed_status` always has left at least, in a battle of `dt` seconds a frame.
pub fn lease_hold(dt: f64) -> f64 {
    2. * dt
}

/// The targets an owner's `lease_timed_status` holds and the instance (`Buff::seq`) on each, per status key.
#[derive(Debug, Default)]
pub struct StatusLeases(BTreeMap<&'static str, Vec<(usize, u64)>>);

/// The seconds a condition has held, for a frame-end listener that sleeps while it does: brought up to date
/// (`run`) each time the listener is called, it counts the frames slept through too.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeldClock {
    pub seconds: f64,
    held: bool,
    /// The first frame not counted yet.
    next: u32,
}

impl HeldClock {
    /// Count up to and including frame `tick`, in which the condition is `held`.
    pub fn run(&mut self, dt: f64, tick: u32, held: bool) -> f64 {
        if tick >= self.next {
            let slept = if self.held { tick - self.next } else { 0 };
            // Frame by frame: the sum rounds as a count kept every frame does.
            for _ in 0..slept + u32::from(held) {
                self.seconds += dt;
            }
        }
        (self.held, self.next) = (held, tick + 1);
        self.seconds
    }

    /// When it will show `seconds` if the condition goes on as it is.
    pub fn reaches(&self, dt: f64, seconds: f64) -> f64 {
        if self.held {
            f64::from(self.next - 1) * dt + (seconds - self.seconds).max(0.)
        } else {
            ON_CHANGE
        }
    }
}
