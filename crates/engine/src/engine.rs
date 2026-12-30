mod attack;
mod attacks;
pub use attacks::{Landing, Payload, ReturningAttack};
mod attract;
mod aura;
mod period;
pub use period::{Beat, BuffTicker, Cadence, First, OnExit, Schedule};
pub use aura::{ContactClocks, Deployment, DEATH_IN_RANGE, FRONT, Grant, HeldClock, MASS_LOSS, StatusLeases, lease_hold};
mod deployment_poll;
use deployment_poll::{DeployTerms, SeatDeployments, SummonCard};
mod displacement;
mod doll;
mod fear;
pub use attack::accuracy::{AttackCast, MissChance};
pub use attack::heal::HealOptions;
pub use attack::helpers::{
    AttackType, CANCELLED, DAMAGE_WITHOUT_MODIFY, DamageCancellation, DamageEvent, ModifierKey,
    StatusEvent,
};
/// Target-side permission check for damage that skips the hit events.
#[derive(Debug)]
pub struct SkippedDamageFilter(pub fn(&Battle, usize, &DamageEvent) -> bool);

pub mod hooks;
mod pursuit;
pub use displacement::{Pull, PushDirection};
pub use simcore_model::combat::DeathReason;
mod lifecycle;
pub(crate) mod map_units;
mod movement;
mod presence;
pub use presence::Revision;
use presence::Shared;
mod skills;
pub use skills::{SkillActivation, SpGainOptions, SpSource};
pub mod stage;
mod targeting;
pub use targeting::{EnemyTiles, HealFilter, RadiusOrder, TileCoverage};
mod team_field;
use crate::spec_check::{BattleInput, BattleKind};
use crate::{
    effect_content::*,
    grid::{Grid, Tile},
    math::hypot,
    rng::Rng,
    unit_content::*,
    wave_content::*,
};
use serde_json::{Value, json};
use simcore_model::{
    battle_spec::{CarryState, DeviceOwners},
    route::{RouteRow, Step, whole_tile},
    state::ContentState,
};
use simcore_model::token_category::{DEFAULT, category};
use simcore_season::field::{FieldRows, kit_id};
use stage::StageRules;
use std::collections::VecDeque;
use std::{rc::Rc, sync::Arc};
use std::{any::Any, cell::Cell};
use team_field::TeamField;
#[path = "timers.rs"]
mod timers;
#[path = "unit_runtime.rs"]
mod unit_runtime;
pub use unit_runtime::{SpiritTile, UnitImpact};
#[path = "wave_runtime.rs"]
pub(crate) mod wave_runtime;
use timers::{Action, Timer};
pub use timers::HitMemory;
#[path = "area.rs"]
mod area;
/// How a direct attack applies damage, independent of the projectile animation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AttackPath {
    #[default]
    Melee,
    Ranged,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamagePath {
    Melee,
    Ranged,
    NotApplicable,
}

impl From<AttackPath> for DamagePath {
    fn from(path: AttackPath) -> Self {
        match path {
            AttackPath::Melee => Self::Melee,
            AttackPath::Ranged => Self::Ranged,
        }
    }
}

pub use movement::EnemyRelocation;
pub use wave_runtime::{
    CompanionDeath, EnemyAttackProfile, EnemyShotTarget, NoTarget, StaticEnemy, WaveChildSpawn, WaveRegistry,
    WaveSchedule, WaveTimer,
};
#[path = "effect_runtime.rs"]
mod effect_runtime;
#[path = "token_content.rs"]
mod token_content;
pub use token_content::{RedeployCost, SummonPlacement};
use token_content::{Token, TokenKind};
/// Source ATK and target identities at launch. Delayed ground strikes can read a dead target's last position.
#[derive(Clone, Debug)]
pub struct LaunchSnapshot {
    pub attack: f64,
    pub targets: Vec<LaunchTarget>,
}
#[derive(Clone, Copy, Debug)]
pub struct LaunchTarget {
    pub actor: usize,
    pub deployment: u32,
    pub position: (f64, f64),
}
impl Battle {
    pub fn snapshot_targets(&self, source: usize, targets: &[usize]) -> LaunchSnapshot {
        LaunchSnapshot {
            attack: self.actors[source].s.atk,
            targets: targets
                .iter()
                .map(|&actor| {
                    let a = &self.actors[actor];
                    LaunchTarget {
                        actor,
                        deployment: a.seq,
                        position: (a.x, a.y),
                    }
                })
                .collect(),
        }
    }
}
pub type SimResult<T> = Result<T, String>;
const DEFAULT_PROJECTILE_AGE: f64 = 10.; // seconds
pub use simcore_model::wave_content::Frame;
/// Animation clips are authored at 30 frames a second, whatever the battle's own frame (`Battle::dt`).
pub const CLIP_FRAME: f64 = 1. / 30.;
/// The movement turns an enemy stands for a skill cast of `seconds` (endless when infinite): the cast's
/// frames and one on each side, the frame it picks the skill and the frame it goes back to moving.
pub fn cast_turns(frame: Frame, seconds: f64) -> u32 {
    if seconds.is_infinite() {
        return u32::MAX;
    }
    (seconds / frame.seconds - 1e-6).ceil().max(0.) as u32 + 2
}
/// Seconds from one check of the automatic skills to the next, waited out in whole frames.
const AUTO_CAST_POLL: f32 = 0.2;
/// After a successful automatic cast the unit can try again on the eleventh poll.
const AUTO_CAST_BLOCK_POLLS: u32 = 10;
/// The cooldown, in seconds, of the other automatic operation rules.
const AUTO_OP_COOLDOWN: f64 = 3.;
use simcore_model::json::{list, num, tile};
fn mods(v: &Mods) -> Value {
    Value::Object(v.iter().map(|(k, n)| (k.clone(), json!(n))).collect())
}
/// A base attribute under cultivation (养成): the base is multiplied before any buff and rounded to a
/// whole number. The factor is a 32-bit float.
pub fn cultivated(base: f64, factor: f64) -> f64 {
    if factor == 1. {
        base
    } else {
        f64::from((base as f32 * factor as f32).round_ties_even())
    }
}

/// A cooldown with less than this left has run out.
const TIMER_EPS: f64 = 1e-5;
/// Half a frame of 1/30 s, in a leader fight too, less that tolerance. A cast that fills the attack interval drops
/// a remainder below it.
const HALF_FRAME: f64 = 0.5 / 30. - TIMER_EPS;

/// The due turn determines readiness. The original duration preserves fractional seconds for rescaling.
#[derive(Clone, Copy, Debug, Default)]
struct Deadline {
    start: u32,
    due: u32,
    duration: f64,
}

impl Deadline {
    fn after(turn: u32, dt: f64, duration: f64, tolerance: f64) -> Self {
        if duration <= 0. {
            return Self::default();
        }
        let frames = ((duration - tolerance) / dt).ceil() as u32;
        Self { start: turn, due: turn.saturating_add(frames.max(1)), duration }
    }

    fn left(self, turn: u32, dt: f64) -> f64 {
        if turn >= self.due { 0. } else { self.duration - f64::from(turn - self.start) * dt }
    }
}

/// Opening and hold use battle ticks. Skill duration counts the steps consumed by that skill.
#[derive(Debug, Default)]
struct CastPhase {
    wait: Deadline,
    through: u32,
}

impl CastPhase {
    fn start(tick: u32, dt: f64, seconds: f64) -> Self {
        Self { wait: Deadline::after(tick, dt, seconds, 1e-9), through: tick }
    }

    fn active(&self) -> bool {
        self.through < self.wait.due
    }

    fn finite(&self) -> bool {
        self.wait.duration.is_finite()
    }

    fn left(&self, dt: f64) -> f64 {
        self.wait.left(self.through, dt)
    }

    fn replace(&mut self, dt: f64, seconds: f64) {
        *self = Self::start(self.through, dt, seconds);
    }

    fn advance_to(&mut self, tick: u32) -> bool {
        self.through = tick;
        tick >= self.wait.due
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Cooldown {
    wait: Deadline,
    period: f64,
}

fn ids(v: &[usize]) -> Vec<usize> {
    v.iter().map(|i| i + 1).collect()
}
/// Optional ordering and absorption limits for a buff that reacts to incoming damage.
#[derive(Clone, Copy, Debug, Default)]
pub struct BuffInjury {
    pub priority: i32,
    pub shield_types: Option<&'static [DamageType]>,
    pub keep_empty_shield: bool,
    /// Private injury absorption: subtract without a block and remove after the hit settles.
    pub scripted_barrier: bool,
    pub fixed_reduction: Option<FixedDamageReduction>,
    pub physical_block_probability: f64,
    /// Chance to block HP damage of any type (physical, arts, true, elemental).
    pub block_probability: f64,
    /// Only the buff whose block roll actually stopped the hit is notified.
    pub on_block: Option<fn(&mut Battle, usize)>,
    pub conditional_shield: Option<ConditionalShield>,
    /// Modify this buff's incoming amount before its shield consumes the hit.
    pub adjust: Option<fn(&Actor, &DamageEvent, &mut f64)>,
    pub dodge: Option<InjuryDodge>,
    pub reaction: Option<InjuryReaction>,
    /// Observe the remainder of this hit at this buff's position, including cancellations.
    pub observe: Option<InjuryObserver>,
}

/// One flat subtraction per group and HP damage type.
#[derive(Clone, Copy, Debug, Default)]
pub struct FixedDamageReduction {
    pub group: Option<&'static str>,
    pub phys: f64,
    pub arts: f64,
    pub true_damage: f64,
    pub elemental: f64,
}

impl FixedDamageReduction {
    fn amount(self, kind: DamageType) -> f64 {
        match kind {
            DamageType::Phys => self.phys,
            DamageType::Arts => self.arts,
            DamageType::True => self.true_damage,
            DamageType::Elemental => self.elemental,
            _ => 0.,
        }
    }
}

pub type InjuryObserver = fn(&mut Battle, usize, &Buff, &DamageEvent, f64, bool);

/// A layered shield that blocks only matching hits. Its layers are counted apart from the ordinary
/// hit-count shield.
#[derive(Clone, Copy, Debug)]
pub struct ConditionalShield {
    pub layers: u32,
    pub matches: fn(&Battle, usize, &DamageEvent) -> bool,
}

/// Without a probability the dodge always succeeds and draws no random number.
#[derive(Clone, Copy, Debug)]
pub struct InjuryDodge {
    pub matches: fn(&Battle, usize, &DamageEvent) -> bool,
    pub probability: Option<f64>,
    pub consume_on_success: bool,
}

pub type InjurySettled = fn(&mut Battle, usize, &DamageEvent);

/// A scripted injury effect that can react only after the remaining dodge rolls.
#[derive(Clone, Copy, Debug)]
pub struct InjuryReaction {
    pub ready: fn(&Battle, usize, &DamageEvent) -> bool,
    /// Given the target, the source of the buff, the hit and the damage left at this buff's turn.
    pub apply: fn(&mut Battle, usize, Option<usize>, &DamageEvent, &mut f64) -> Option<InjurySettled>,
}

/// A buff's shield and injury callbacks, stored outside the inline record.
#[derive(Clone, Debug, Default)]
pub struct InjuryFields {
    pub shield: i32,
    absorption: f64,
    pub injury: BuffInjury,
    /// Runs inside injury when the last hit shield or barrier is consumed.
    pub on_injury_remove: Option<hooks::BuffOnRemove>,
}

impl std::ops::Deref for Buff {
    type Target = InjuryFields;
    fn deref(&self) -> &Self::Target {
        static EMPTY: std::sync::LazyLock<InjuryFields> =
            std::sync::LazyLock::new(InjuryFields::default);
        self.reactions.as_deref().unwrap_or_else(|| &EMPTY)
    }
}

impl std::ops::DerefMut for Buff {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.reactions.get_or_insert_with(Box::default)
    }
}

pub const NO_COMBAT: &str = "ab:noCombat";

#[derive(Clone, Debug)]
pub struct Buff {
    pub seq: u64,
    pub key: String,
    abnormal: bool,
    pub(super) catalogue_status: bool,
    /// Whether resistance shortens this status's duration.
    pub resistible: bool,
    /// The status name when it differs from the key, set by `new_status_as`.
    status_alias: Option<&'static str>,
    fear: Option<fear::Stamp>,
    /// Where an attraction leads.
    lure: Option<Tile>,
    pub source: Option<usize>,
    pub left: f64,
    mods: std::cell::OnceCell<Value>,
    compiled: attributes::Compiled,
    pub flags: Value,
    pub persist: bool,
    /// Pause route movement during windup, while route waits still advance.
    pub hold_route_movement: bool,
    /// Delay after release for this individual source of stealth.
    pub stealth_restore: f64,
    enemy_bleed: Option<EnemyBleed>,
    /// Periodic callback on the bearer, run before the buff's timer.
    pub ticker: Option<BuffTicker>,
    /// Called after natural expiry removes this instance.
    pub on_expire: Option<hooks::BuffOnRemove>,
    reactions: Option<Box<InjuryFields>>,
    pub stacks: usize,
    /// Independently timed same-key instances, capped by this count. None replaces by key.
    pub independent_limit: Option<usize>,
    /// The state this buff is on its bearer whoever gives it (aura.rs override groups, e.g. MASS_LOSS).
    pub override_group: Option<&'static str>,
    // Strength of an effect of which one source counts, its `Grant` priority and number in line, and the grants waiting behind it.
    value: Option<f64>,
    priority: i32,
    order: u32,
    tail: Option<Box<Held>>,
    /// How many `lease_timed_event`s hold it: until the last lets go, its time does not run below `aura::lease_hold`.
    leases: u32,
}
impl Buff {
    /// What is left of it after `step` more seconds.
    fn after(&self, dt: f64, step: f64) -> f64 {
        if self.leases > 0 {
            (self.left - step).max(aura::lease_hold(dt))
        } else {
            self.left - step
        }
    }
}

/// Installation and removal update effect order and terrain keys.
/// Enemy callbacks and terrain can also tick permanent buffs.
#[derive(Clone, Copy, Debug)]
struct BuffWork {
    first: usize,
    first_callback: usize,
    enemy_callbacks: bool,
}

impl BuffWork {
    fn new(actor: &Actor, enemy_callbacks: bool, has_pulse: impl Fn(&str) -> bool) -> Self {
        let buffs = &actor.buffs;
        let first_callback = if enemy_callbacks {
            0
        } else {
            buffs
                .iter()
                .position(|b| has_pulse(&b.key))
                .unwrap_or(buffs.len())
        };
        let first = if actor.attrs.timed {
            buffs[..first_callback]
                .iter()
                .position(|b| b.left.is_finite() || b.ticker.is_some() || b.enemy_bleed.is_some())
                .unwrap_or(first_callback)
        } else {
            first_callback
        };
        Self {
            first,
            first_callback,
            enemy_callbacks,
        }
    }

    /// A plain countdown cannot mutate another effect until it expires. Do
    /// the same subtraction in place, then snapshot only the remaining suffix.
    /// Re-read tickers: a delayed pulse may attach to an existing timed buff.
    fn advance_prefix(self, dt: f64, buffs: &mut [Buff]) -> usize {
        for (at, b) in buffs[..self.first_callback]
            .iter_mut()
            .enumerate()
            .skip(self.first)
        {
            if b.ticker.is_some() || b.enemy_bleed.is_some() || b.resistible {
                return at;
            }
            if b.left.is_finite() {
                let left = b.after(dt, dt);
                if left <= 1e-9 {
                    return at;
                }
                b.left = left;
            }
        }
        self.first_callback
    }
}

#[derive(Clone, Copy, Debug)]
struct EnemyBleed {
    amount: f64,
    elapsed: f64,
}
impl EnemyBleed {
    fn pulse(&mut self, dt: f64) -> Option<f64> {
        self.elapsed += dt;
        if self.elapsed < 1. - 1e-9 {
            return None;
        }
        self.elapsed -= 1.;
        Some(self.amount)
    }
}
#[derive(Clone, Debug)]
struct Held {
    grant: Grant,
    /// Number in line: of two equal priorities the lower one holds.
    order: u32,
    until: f64,
    mods: Value,
    /// Who granted this waiting entry (withdraw_strongest; the entry's source once it is promoted).
    source: Option<usize>,
    /// Its clock, which stands still while it waits.
    ticker: Option<BuffTicker>,
    tail: Option<Box<Held>>,
}
// Waiting grants keep their own expiry. Even a shorter one can take over if the current source leaves early.
// held_take_best selects the next holder independently of insertion order.
/// Add a waiting grant at `now`: the ended ones go, and so does the earlier grant of the same source (a source's new grant
/// replaces its old one — 同源刷新); a source-less grant replaces an equal one that ends no later.
fn held_push(tail: Option<Box<Held>>, mut incoming: Box<Held>, now: f64) -> Option<Box<Held>> {
    let mut kept = None;
    let mut next = tail;
    while let Some(mut held) = next {
        next = held.tail.take();
        let same = (held.grant.value - incoming.grant.value).abs() <= 1e-12;
        let replaced = match (held.source, incoming.source) {
            (Some(a), Some(b)) => a == b,
            (None, None) => same && held.until <= incoming.until,
            _ => false,
        };
        if replaced && same {
            incoming.order = held.order; // refreshed, it keeps its place
            incoming.ticker = held.ticker;
        }
        if held.until > now && !replaced {
            held.tail = kept;
            kept = Some(held);
        }
    }
    incoming.tail = kept;
    Some(incoming)
}
/// The first grant in the queue still running at `now` (`Grant`) and the other running ones as its waiting list.
fn held_take_best(tail: Option<Box<Held>>, now: f64) -> Option<Box<Held>> {
    let mut live = Vec::new();
    let mut next = tail;
    while let Some(mut held) = next {
        next = held.tail.take();
        if held.until > now {
            live.push(held);
        }
    }
    let mut best = 0;
    for (k, h) in live.iter().enumerate().skip(1) {
        let b = &live[best];
        if (h.grant.priority, b.order) > (b.grant.priority, h.order) {
            best = k;
        }
    }
    if live.is_empty() {
        return None;
    }
    let mut top = live.remove(best);
    let mut rest = None;
    for h in live.into_iter().rev() {
        h_link(&mut rest, h);
    }
    top.tail = rest;
    Some(top)
}
/// The waiting grants without those of `source`.
fn held_strip(tail: Option<Box<Held>>, source: usize) -> Option<Box<Held>> {
    let mut held = tail?;
    let rest = held_strip(held.tail.take(), source);
    if held.source == Some(source) {
        rest
    } else {
        held.tail = rest;
        Some(held)
    }
}
fn h_link(list: &mut Option<Box<Held>>, mut h: Box<Held>) {
    h.tail = list.take();
    *list = Some(h);
}
// Values of a buff that are kept outside the attribute modifiers.
const BUFF_LOCAL_MODS: &[&str] = &["buffDamageMul", "statusResistance", "shield"];

mod attributes;
pub use attributes::{Attr, Flag};
use attributes::{Attributes, MOD_KEYS, flag_mask};
impl Buff {
    fn state_mods(&self) -> std::borrow::Cow<'_, Value> {
        use std::borrow::Cow;
        let Some(mods) = self.mods().as_object() else {
            return Cow::Borrowed(self.mods());
        };
        if !BUFF_LOCAL_MODS.iter().any(|key| mods.contains_key(*key)) {
            return Cow::Borrowed(self.mods());
        }
        let visible: serde_json::Map<_, _> = mods
            .iter()
            .filter(|(key, _)| !BUFF_LOCAL_MODS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        Cow::Owned(if visible.is_empty() {
            Value::Null
        } else {
            Value::Object(visible)
        })
    }

    /// Whether `source` holds this effect or waits behind it (`apply_strongest`).
    #[inline]
    pub fn grants_from(&self, source: usize) -> bool {
        self.grant_from(source).is_some()
    }

    /// `source`'s grant of this effect, holding it or waiting behind the holder
    /// (`apply_strongest`).
    pub(in crate::engine) fn grant_from(&self, source: usize) -> Option<Grant> {
        if self.source == Some(source) {
            return Some(Grant { value: self.value.unwrap_or(0.), priority: self.priority });
        }
        let mut held = self.tail.as_deref();
        while let Some(h) = held {
            if h.source == Some(source) {
                return Some(h.grant);
            }
            held = h.tail.as_deref();
        }
        None
    }

    /// The number a new grant of this effect gets in line.
    fn next_in_line(&self) -> u32 {
        let mut last = self.order;
        let mut held = self.tail.as_deref();
        while let Some(h) = held {
            last = last.max(h.order);
            held = h.tail.as_deref();
        }
        last + 1
    }

    /// The buff that takes over when this one ends with `next` first in line.
    fn succeeded_by(&self, next: Held, now: f64) -> Self {
        let mut b = Buff::new(&self.key, next.mods);
        b.left = next.until - now;
        b.source = next.source;
        b.catalogue_status = self.catalogue_status;
        b.status_alias = self.status_alias;
        b.abnormal = self.abnormal;
        b.value = Some(next.grant.value);
        b.priority = next.grant.priority;
        b.order = next.order;
        b.ticker = next.ticker;
        b.tail = next.tail;
        b
    }

    pub fn absorption(&self) -> f64 {
        self.mods
            .get()
            .and_then(|v| v["shield"].as_f64())
            .unwrap_or(self.absorption)
    }

    /// HP shield on a detached buff descriptor, independent of visible Attribute mods.
    pub fn set_absorption(&mut self, hp: f64) {
        if let Some(legacy) = self.mods.get_mut().and_then(|v| v.get_mut("shield")) {
            *legacy = json!(hp);
        } else {
            self.absorption = hp;
        }
    }
    pub fn mods(&self) -> &Value {
        self.mods.get_or_init(|| self.compiled.as_json())
    }

    /// Numeric modifiers only: compiled directly, and the dynamic map is built only when something asks for
    /// it.
    pub fn stats<const N: usize>(key: &str, stats: [(Attr, f64); N]) -> Self {
        let mut b = Self::new(key, Value::Null);
        b.mods = Default::default();
        b.compiled = attributes::Compiled::numeric(stats);
        b
    }
    /// A buff that counts as a status, such as weightless.
    pub fn new_status(key: &str, mods: Value) -> Self {
        let mut buff = Self::new(key, mods);
        buff.catalogue_status = true;
        buff
    }

    /// A buff whose status name differs from its key (缇缇's `titi:ward` counts as `sleep`): status queries
    /// (`has_catalogue_status`, the `entered` flag of a status application) read `status`, removal reads
    /// the key.
    pub fn new_status_as(key: &str, status: &'static str, mods: Value) -> Self {
        let mut buff = Self::new_status(key, mods);
        buff.status_alias = Some(status);
        buff
    }

    /// The status name, or the key when no separate name is set.
    pub fn status_key(&self) -> &str {
        self.status_alias.unwrap_or(&self.key)
    }

    pub fn new(key: &str, mods: Value) -> Self {
        Self {
            seq: 0,
            key: key.into(),
            abnormal: Status::abnormal_buff_key(key),
            catalogue_status: false,
            resistible: false,
            status_alias: None,
            lure: None,
            fear: None,
            source: None,
            left: f64::INFINITY,
            mods: mods.into(),
            compiled: Default::default(),
            flags: Value::Null,
            persist: false,
            hold_route_movement: false,
            stealth_restore: 3.,
            enemy_bleed: None,
            ticker: None,
            on_expire: None,
            reactions: None,
            stacks: 1,
            independent_limit: None,
            override_group: None,
            value: None,
            priority: 0,
            order: 0,
            tail: None,
            leases: 0,
        }
    }
    fn state_absorption(&self) -> f64 {
        if self.injury.scripted_barrier {
            0.
        } else {
            self.absorption()
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Stats {
    hp: f64,
    pub atk: f64,
    def: f64,
    res: f64,
    aspd: f64,
    bat: f64,
    block: f64,
    pub speed: f64,
    regen: f64,
    sp_rate: f64,
    pub taunt: f64,
}
#[derive(Clone, Debug)]
enum Leg {
    Move(MoveCheckpoint, bool),
    Wait(f64),
    Hide,
    Appear(Tile),
}
#[derive(Clone, Copy, Debug)]
struct MoveCheckpoint {
    tile: Tile,
    target: (f64, f64),
    reach_distance: f64,
    always_check: bool,
}

impl MoveCheckpoint {
    fn centered(tile: Tile) -> Self {
        Self {
            tile,
            target: (f64::from(tile.1), f64::from(tile.0)),
            reach_distance: 0.,
            always_check: false,
        }
    }

    fn new(tile: Tile, offset: (f64, f64), reach_distance: f64) -> Self {
        let target = (f64::from(tile.1) + offset.0, f64::from(tile.0) + offset.1);
        Self {
            tile,
            target,
            reach_distance,
            always_check: false,
        }
    }

    fn reached(self, x: f64, y: f64) -> bool {
        let (dx, dy) = (self.target.0 - x, self.target.1 - y);
        let radius = self.reach_distance.max(0.05);
        dx.abs() <= radius && dy.abs() <= radius && crate::math::hypot(dx, dy) <= radius
    }
}
const MAX_BATTLE_SECONDS: f64 = 3600.;
/// Seconds between the release of the DP lock and the start of the wave schedule.
const COST_UNLOCK_BEFORE_WAVE: f64 = 0.5;
/// Seconds between two pieces set down in the opening: always in joint defence, at most in the other fights.
const DROP_INTERVAL: f32 = 0.15;
/// Whether the deployment cost rises at fight second `now` of a fight whose schedule starts at `lead_in`.
fn cost_rises(now: f64, lead_in: f64) -> bool {
    now >= lead_in - COST_UNLOCK_BEFORE_WAVE - 1e-9
}
/// The buff that holds an enemy during its entrance (`EnemyDef::born_delay`).
pub const BORN_STATE: &str = "born";

#[derive(Clone, Copy, Debug)]
struct ToExit {
    from: (f64, f64),
    leg: usize,
    legs: usize,
    version: u32,
    flying: bool,
    distance: f64,
}

#[derive(Clone, Debug, Default)]
struct Route {
    legs: Vec<Leg>,
    leg: usize,
    path: Vec<Tile>,
    point: usize,
    planned: Option<Tile>,
    stable_node: Option<Tile>,
    velocity: (f64, f64),
    avoid: (f64, f64),
    avoid_frames: u8,
    version: u32,
    wait: Option<f64>,
    start: Tile,
    patrol: bool,
    stationary_end: Option<(f64, f64)>,
    /// The tile an ability directs the enemy to walk to.
    trace: Option<MoveCheckpoint>,
    cursor_offset: (f64, f64),
    spawn_random: (f64, f64),
    visit_every_checkpoint: bool,
    /// The last way to the exit worked out, and from where.
    to_exit: Cell<Option<ToExit>>,
    // Children and passengers may only carry the remaining legs.
    has_checkpoints: bool,
}
/// Callbacks can redeploy an old ally before or after the current slot.
/// Only visit later indices that already existed when this pass started.
/// Between index rebuilds the list can grow, but is never compacted.
struct FramePass {
    slot: usize,
    next_actor: usize,
    end: usize,
}

impl FramePass {
    fn new(start: usize, end: usize) -> Self {
        Self {
            slot: start,
            next_actor: start,
            end,
        }
    }

    #[inline]
    fn next(&mut self, order: &[usize]) -> Option<usize> {
        while let Some(&i) = order.get(self.slot) {
            if i >= self.end {
                break;
            }
            self.slot += 1;
            if i >= self.next_actor {
                self.next_actor = i + 1;
                return Some(i);
            }
        }
        None
    }
}

/// When a mode switch that waits for the enemy's attacks comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModeSwitch {
    AttackEnd,
    NextAttack,
}

#[derive(Debug, Default)]
struct SwingTargets {
    targets: Vec<(usize, u32)>,
    missed: bool,
}

/// What every frame reads of every actor comes first, laid out in this order: a pass over all the actors of a battle
/// then touches one or two cache lines of each.
#[derive(Debug, Default)]
#[repr(C, align(64))]
pub struct Actor {
    fields: ActorFields,
    hp: Cell<f64>,
    seq: u32,
    /// Listed in `Battle::acting_allies`.
    acting: bool,
    /// The attack can begin this frame (Actor::attack_ready).
    ready: bool,
    /// Nobody blocked the enemy as its last attack began.
    swing_free: bool,
    /// `cast_seconds` is that of an attack under way.
    cast_timed: bool,
    enemy: Option<Rc<EnemyDef>>,
    /// `enemy` as it entered, before any change of form.
    entered_as: Option<Rc<EnemyDef>>,
    op: Option<Rc<UnitContent>>,
    cd: Cooldown,
    other_cd: Cooldown,
    cd_of_combat: bool,
    attack_turn: u32,
    removed: bool,
    /// An operator's wind-up under way; the wind-up itself is in Battle::windups.
    windup_on: bool,
    swinging: bool,
    /// A skill is opening and its SP has yet to be spent.
    casting: bool,
    range_dirty: bool,
    /// A replacement skill registered on the tick: its SP is spent and its ability takes
    /// the next attack.
    replacing: bool,
    /// The skill's cast is running, from its start to finish_cast.
    cast_live: bool,
    had_target: Option<bool>,
    held: Vec<usize>,
    target_wait: targeting::TargetWait,
    pursuit: Option<pursuit::Pursuit>,
    field_owner: Option<usize>,
    attrs: Attributes,
    sp: f64,
    charges: usize,
    skill_hold: CastPhase,
    skill_cost_flat: f64,
    skill_cost_override: Option<f64>,
    /// The whole SP one cast costs now (`sp_cost`).
    skill_price: f64,
    /// The current deployment still has an unfinished attack with an attack-end event pending.
    pub(crate) cast_open: Option<u32>,
    /// The skill's last round is spent and it runs on to the end of that attack.
    pub(crate) last_round: bool,
    /// The frame that started the closing clock, which that frame's own skill tick leaves alone; for
    /// `ends_on_landing`, the frame the last round was fired in.
    pub(crate) closing_from: u32,
    /// The tick an attack under way strikes on (enemies with attack timing, operators with a
    /// wind-up). An operator's wind-up keeps its locked targets in `swing` and `swinging` set, as an enemy's does.
    strike_tick: u32,
    block_ticker: movement::BlockTicker,
    begin: CastPhase,
    /// Time in seconds when this cast leaves its attack state.
    attack_state_until: f64,
    regen_elapsed: f64,
    sp_clock: skills::SpClock,
    sp_bonus: Option<skills::SpTimeBonus>,
    duration: CastPhase,
    enemy_carrier: Option<usize>,
    gauges: attack::element::Gauges,
    pub(crate) block_slide: Option<movement::BlockSlide>,
    range_mask: targeting::RangeMask,
    range_keys: Vec<u16>,
    indexed: Option<(f64, f64)>,
    indexed_body: targeting::IndexedBody,
    commit: Vec<usize>,
    /// The targets the attack under way has locked, each with its deployment.
    swing: SwingTargets,
    stand: f64,
    /// Movement turns still to stand through for an enemy skill cast (Actor::hold_turns).
    held_turns: u32,
    route: Route,
    // From here on: what a frame seldom reads.
    boomerangs_out: (u32, usize),
    token: Option<Token>,
    summon_card: Option<usize>,
    summon_counted: bool,
    summon_no_occupy: bool,
    summon_no_state_update: bool,
    summon_allows_overlap: bool,
    summon_excludes_walk_enemy: bool,
    summon_allows_walk_enemy_in_range: bool,
    return_payment: RedeployCost,
    /// A felled RallyPoint waiting to stand up.
    recovering: bool,
    auto_deploy_condition: Option<fn(&Battle, usize, Tile) -> bool>,
    carry: CarryState,
    move_speed_floor: f64,
    unite_runtime: bool,
    /// Back from its first exit of a leader battle.
    escaped: bool,
    key: String,
    name: Value,
    uid: Value,
    wave: WaveSchedule,
    device_obstacle: bool,
    input: Option<Rc<Value>>,
    boss: bool,
    base: Stats,
    defer_deploy: bool,
    removing: bool,
    /// Switched out into its player's hand: its card is no longer on the board (TeamField's bench holds it).
    benched: bool,
    home: Tile,
    first_granted_bond: Option<usize>,
    aggro: i64,
    /// A map unit placed at the opening is created before any piece: its rank among them (negative).
    opening_rank: Option<i64>,
    /// The timing of the enemy's attack last begun; the enemy may be blocked or freed before it strikes.
    swing_timing: Option<simcore_model::wave_content::AttackTiming>,
    /// The index of the enemy's attack mode; 0 is the default one.
    enemy_mode: usize,
    /// The mode it goes to with its attacks (switch_enemy_mode_after_attack, switch_enemy_mode_before_attack).
    pending_mode: Option<(usize, ModeSwitch)>,
    /// Currently attached character mode, starting in the skill-defined default.
    attack_mode: usize,
    /// How the attack under way waits for what it launched.
    shot_wait: simcore_model::wave_content::ShotWait,
    mode_blocks_attack: bool,
    attack_action: Option<fn(&mut Battle, usize) -> bool>,
    trigger_override: Option<Box<(SkillTrigger, Option<Range>)>>,
    /// Track the deployment that began this attack sequence
    /// so only the first three-part attack plays its opening.
    pub(crate) attack_streak: Option<u32>,
    skill_casts: u32,
    /// The tick the current or last skill was cast on.
    skill_tick: u32,
    /// The attack under way, or the last one, is the double one a talent's chance replaced it by.
    pub double_attack: bool,
    op_ready: f64,
    /// Automatic skill checks still to skip after an automatic cast.
    poll_block: Option<u32>,
    /// Automatic skills are checked in battle-start deployment order.
    poll_seq: Option<i64>,
    /// The skill is ready again at this time.
    skill_ready_at: f64,
    /// The root ability is in its pre-delay: its spell comes on `spell_serial`'s event unless interrupted first.
    spell_pending: bool,
    /// The tick at which the replacement skill's trigger may search again.
    trigger_ready_tick: u32,
    spell_serial: u32,
    last_spell_end: Option<u32>,
    /// Counts root-ability casts: a scheduled finish belongs to the cast it was scheduled for.
    cast_serial: u32,
    /// Shots the live cast waits for before it finishes.
    cast_shots: Vec<u64>,
    /// The targets the cast took at its start for its spell (SpellTargets::AtStart), set by the skill's kit.
    spell_targets: Vec<usize>,
    /// The root attack spell's selection at cast start, including an empty selection.
    locked_strike: Option<(Vec<LaunchTarget>, bool)>,
    /// Defer an immediate skill end until after spending SP. A true value marks an interruption.
    cast_end: Option<bool>,
    /// Apply charges refunded during activation after spending SP.
    cast_refund: usize,
    /// The last cast started at full charges of a skill that stores more than one.
    charged_cast: bool,
    ammo: usize,
    /// Rounds of this cast's magazine that are gone, and how many `refill_ammo` has given back.
    ammo_spent: usize,
    ammo_refilled: usize,
    next_cast: f64,
    respawn: f64,
    /// How often its card came back to the deck.
    recycles: u32,
    dealt: f64,
    taken: f64,
    healed: f64,
    kills: u32,
    attacks: u32,
    fear_move: Option<fear::Movement>,
    steering: (f64, f64),
    /// When the 0.5 s stop that follows an attack taken by palsy ends.
    palsying_until: f64,
    /// The hold belongs to a cast that a stun does not interrupt: it outlasts a stun.
    held_through_stun: bool,
    /// When palsy strikes an attack begun under it (enemy_turn).
    palsy_deadline: f64,
    moving: bool,
    pause_until: f64,
    balance: displacement::Balance,
    counted: bool,
    in_total: bool,
    exempt_from_timeout_leak: bool,
    /// An enemy-side map device (wave_runtime::StageEnemies): it keeps its own tile outside the road rect
    /// and does not hold the battle open.
    fixed_device: bool,
    children: wave_runtime::Children,
    enemy_list_exit: Option<u32>,
    base_keys: Vec<u16>,
    seen_extend: Option<(i32, i32)>,
    deployed_at: f64,
    /// Frames left of the entrance. Zero once it is over.
    entrance: u32,
    entered_initially: bool,
    last_attack_at: f64,
    exit_reason: Option<DeathReason>,
    last_hit_at: f64,
    fault: Option<String>,
    /// How long the attack under way lasts; see `cast_timed`.
    cast_seconds: f64,
}
/// Fields exposed through the actor's shared dereference.
#[derive(Debug, Default)]
#[repr(C)]
pub struct ActorFields {
    /// Place, life, casting and blocker: read as fields, written through the setters that move the revision on.
    presence: presence::Tracked,
    pub buffs: Vec<Buff>,
    pub content: ContentState,
    pub s: Stats,
    pub device: bool,
    /// A summon whose category lacks DEFAULT (simcore_model::token_category).
    trap_or_item: bool,
    /// Allied motion may be FLY (a flying summon), independently of the liftoff status.
    pub flying_ally: bool,
    pub dir: String,
    pub bonds: Vec<String>,
}
impl std::ops::Deref for ActorFields {
    type Target = presence::Presence;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.presence
    }
}
impl std::ops::Deref for Actor {
    type Target = ActorFields;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.fields
    }
}
impl Actor {
    pub fn cut_remaining_respawn(&mut self, now: f64, seconds: f64) {
        if self.respawn.is_finite() {
            self.respawn = (self.respawn - seconds).max(now);
        }
    }

    pub fn home_tile(&self) -> Tile {
        self.home
    }
    fn attacks_allies(&self) -> bool {
        self.op
            .as_ref()
            .and_then(|unit| unit.skill.as_ref())
            .is_some_and(|skill| skill.attack_allies_and_ignore_abnormal)
    }

    pub fn profession(&self) -> Option<&str> {
        self.op.as_ref().map(|op| op.profession.as_str())
    }
    /// Match the morph pairing against the equipment installed on this operator.
    pub fn apply_equipment_bonds(&mut self, input: &Value, effect: &Value) {
        for bond in equipment_bond_grants(input, effect) {
            if !self.bonds.iter().any(|id| id == bond) {
                self.first_granted_bond.get_or_insert(self.bonds.len());
                self.fields.bonds.push(bond.to_owned());
            }
        }
    }

    /// The unit's definition bonds, before morph item grants.
    pub fn natural_bonds(&self) -> &[String] {
        &self.bonds[..self.first_granted_bond.unwrap_or(self.bonds.len())]
    }

    pub fn character_id(&self) -> Option<&str> {
        self.op.as_ref().map(|op| op.character_id.as_str())
    }
    pub fn nation(&self) -> Option<&str> {
        self.op.as_ref().map(|op| op.nation.as_str())
    }
    pub fn wait_for_next_skill_attack(&mut self, now: f64) {
        self.next_cast = now + self.attack_period();
    }

    pub fn skill_definition(&self) -> Option<&SkillContent> {
        self.op.as_ref()?.skill.as_ref()
    }

    pub fn redeployment_at(&self) -> f64 {
        self.respawn
    }
    /// How many times the skill was cast.
    pub fn skill_casts(&self) -> u32 {
        self.skill_casts
    }

    /// The cast's root ability waits for its spell (its pre-delay).
    pub fn spell_pending(&self) -> bool {
        self.spell_pending
    }

    /// Seconds left in the opening animation, or zero once it ends.
    pub fn skill_begin_left(&self) -> f64 {
        self.begin.left(self.dt())
    }

    /// In the skill state: the begin animation or the cast that follows it. No normal attack runs.
    pub fn in_skill_state(&self) -> bool {
        self.begin.active() || self.skill_hold.active()
    }

    pub fn skill_points(&self) -> f64 {
        self.sp
    }
    pub fn palsying_until(&self) -> f64 {
        self.palsying_until
    }
    fn from_unit(c: Rc<UnitContent>, p: Tile, name: Value, buff_seq: &Rc<Shared>) -> Self {
        let mut u = Self::from_unit_base(c.clone(), p, name);
        u.fields.presence.join(buff_seq, false);
        u.install_initial_trait(&c);
        for t in &c.talents {
            if let Talent::Permanent { key, mods } = t {
                u.put_permanent(key, mods, None);
            }
        }
        u
    }

    fn from_unit_base(c: Rc<UnitContent>, p: Tile, name: Value) -> Self {
        let s = &c.stats;
        let mut u = Actor::new(
            c.id.clone(),
            p,
            Stats {
                hp: s.max_hp,
                atk: s.atk,
                def: s.def,
                res: s.res,
                aspd: s.aspd,
                bat: s.bat,
                block: s.block_count,
                regen: s.hp_regen,
                sp_rate: s.sp_recovery,
                taunt: s.taunt,
                ..Default::default()
            },
        );
        u.name = name;
        u.op = Some(c);
        u.price_skill();
        u
    }

    fn install_initial_trait(&mut self, c: &UnitContent) {
        // The trait goes in before the talents, which also fixes the buff order.
        if let Some(TraitBehavior::InitialFlag { key, flag }) = c.profile.trait_behavior {
            let mut b = Buff::new(key, Value::Null);
            b.flags = json!({(flag): true});
            b.persist = true;
            self.put(b);
        }
    }

    fn put_permanent(&mut self, key: &str, modifiers: &Mods, source: Option<usize>) {
        let mut b = Buff::new(key, mods(modifiers));
        b.source = source;
        b.persist = true;
        self.put(b);
    }

    fn put_roster_talent(&mut self, talent: &Talent, holder: Option<usize>) {
        let Talent::RosterPermanent {
            key,
            mods,
            covers,
            sourced,
            adds,
            ..
        } = talent
        else {
            return;
        };
        if !self.op.as_deref().is_some_and(|c| c.is_covered(*covers)) {
            return;
        }
        if !adds
            && let Some(held) = self.buffs.iter().find(|held| held.key == *key)
            && mods.iter().all(|(name, value)| num(held.mods(), name, 0.) >= *value)
        {
            return;
        }
        let mut buff = Buff::new(key, self::mods(mods));
        buff.source = holder.filter(|_| *sourced);
        buff.persist = true;
        buff.independent_limit = adds.then_some(usize::MAX);
        self.put(buff);
    }
    pub fn new(key: String, p: Tile, base: Stats) -> Self {
        Self {
            steering: movement::steering(&key),
            home: p,
            fields: ActorFields {
                presence: presence::Tracked::at(p.1 as f64, p.0 as f64),
                dir: "RIGHT".into(),
                s: base.clone(),
                trap_or_item: category(&key) & DEFAULT == 0,
                ..ActorFields::default()
            },
            key,
            hp: Cell::new(base.hp),
            base,
            op_ready: f64::NEG_INFINITY,
            poll_block: None,
            poll_seq: None,
            casting: false,
            begin: CastPhase::default(),
            skill_ready_at: f64::NEG_INFINITY,
            spell_pending: false,
            replacing: false,
            trigger_ready_tick: 0,
            spell_serial: 0,
            cast_live: false,
            last_spell_end: None,
            cast_serial: 0,
            cast_shots: Vec::new(),
            spell_targets: Vec::new(),
            locked_strike: None,
            skill_hold: CastPhase::default(),
            cast_end: None,
            cast_refund: 0,
            charged_cast: false,
            next_cast: f64::NEG_INFINITY,
            respawn: f64::INFINITY,
            recycles: 0,
            stand: f64::NEG_INFINITY,
            palsying_until: f64::NEG_INFINITY,
            held_turns: 0,
            held_through_stun: false,
            palsy_deadline: f64::INFINITY,
            swing_timing: None,
            enemy_mode: 0,
            pending_mode: None,
            strike_tick: 0,
            windup_on: false,
            cast_seconds: 0.,
            cast_timed: false,
            ready: false,
            swing_free: false,
            other_cd: Cooldown::default(),
            cd_of_combat: false,
            cast_open: None,
            last_round: false,
            closing_from: u32::MAX,
            attack_mode: 0,
            shot_wait: Default::default(),
            mode_blocks_attack: false,
            attack_streak: None,
            attack_state_until: f64::NEG_INFINITY,
            moving: false,
            pause_until: f64::NEG_INFINITY,
            deployed_at: f64::NEG_INFINITY,
            entrance: 0,
            entered_initially: false,
            last_attack_at: f64::NEG_INFINITY,
            last_hit_at: f64::NEG_INFINITY,
            ..Self::default()
        }
    }
    #[inline]
    pub fn unit_content(&self) -> Option<&UnitContent> {
        self.op.as_deref()
    }
    /// Stored skill charges.
    pub fn charges(&self) -> usize {
        self.charges
    }
    /// The last cast started at full charges of a skill that stores more than one.
    pub fn charged_cast(&self) -> bool {
        self.charged_cast
    }
    /// The opening cast uses a full-charge mark its unit has held since before.
    pub fn use_charge_mark(&mut self) {
        self.charged_cast = true;
    }
    /// Tile keys (row × 21 + column) of the current attack range.
    pub fn range_keys(&self) -> &[u16] {
        &self.range_keys
    }
    pub fn unit_config<T: Any>(&self) -> Option<&T> {
        self.op.as_ref()?.kit_config.as_ref()?.downcast_ref()
    }
    pub fn blocked_enemies(&self) -> &[usize] {
        &self.held
    }
    pub fn blocked_count(&self) -> usize {
        self.held.len()
    }
    pub fn is_blocking(&self) -> bool {
        !self.held.is_empty()
    }
    #[inline]
    pub fn is_enemy(&self) -> bool {
        self.enemy.is_some()
    }
    /// The order this deployment was created in. Map units placed at the opening come before the operators.
    pub(crate) fn birth_order(&self) -> i64 {
        self.opening_rank.unwrap_or(i64::from(self.seq))
    }
    /// The attack state lasts from wind-up through the end
    /// of the cast for units using the timed attack cycle.
    pub fn in_attack_state(&self, now: f64) -> bool {
        self.windup_on
            || (self.enemy.is_some() && self.swinging && self.attack_cycle())
            || now < self.attack_state_until - 1e-9
    }
    /// The mode the enemy is in.
    pub fn enemy_mode(&self) -> usize {
        self.enemy_mode
    }
    /// From now on the enemy attacks with the basic attacks of `mode`. The attack under way ends and the new ones are
    /// ready at once. The mode the enemy is in already changes nothing.
    pub fn switch_enemy_mode(&mut self, mode: usize) {
        self.pending_mode = None;
        if self.enemy_mode != mode {
            self.enemy_mode = mode;
            self.reattach_attacks();
        }
    }
    /// Switch as the attack under way ends.
    pub fn switch_enemy_mode_after_attack(&mut self, mode: usize) {
        self.pending_mode = Some((mode, ModeSwitch::AttackEnd));
    }
    /// Switch as the next attack begins, once the old mode's cooldown has run out.
    pub fn switch_enemy_mode_before_attack(&mut self, mode: usize) {
        self.pending_mode = Some((mode, ModeSwitch::NextAttack));
    }
    /// Make the switch that waits for the attacks, when its moment has come. `ready`: the next attack can begin.
    fn settle_enemy_mode(&mut self, now: f64, ready: bool) {
        if let Some((mode, when)) = self.pending_mode
            && !self.swinging
            && match when {
                ModeSwitch::AttackEnd => now >= self.attack_state_until - 1e-9,
                ModeSwitch::NextAttack => ready,
            }
        {
            self.switch_enemy_mode(mode);
        }
    }
    /// The enemy enters another form: the attack under way ends, and both basic attacks are ready at once.
    pub fn reattach_attacks(&mut self) {
        self.interrupt_swing();
        self.attack_state_until = f64::NEG_INFINITY;
        self.cast_timed = false;
        self.attack_streak = None;
        self.other_cd = Cooldown::default();
        self.cd_of_combat = self.blocker.is_some();
        self.reset_attack_cooldown();
    }
    /// The enemy's basic attack as it stands, free or blocked. A later attack of the same stay plays no opening.
    pub(crate) fn enemy_attack_timing(&self) -> Option<simcore_model::wave_content::AttackTiming> {
        let (free, blocked) = self.enemy.as_ref()?.basic_attacks(self.enemy_mode);
        let timing = if self.blocker.is_some() { blocked } else { free }?;
        Some(if self.attack_streak == Some(self.seq) {
            timing.continued()
        } else {
            *timing
        })
    }
    /// The enemy's basic attack at its present interval: seconds to the strike and from there to the end.
    pub fn attack_swing(&self) -> Option<(f64, f64)> {
        self.enemy.as_ref()?.attack_swing(
            self.enemy_attack_timing(),
            self.interval(),
            self.slow_down(),
        )
    }
    /// The enemy uses the timed normal attack cycle specified by its record.
    pub fn attack_cycle(&self) -> bool {
        self.enemy
            .as_ref()
            .is_some_and(|d| d.basic_attacks(self.enemy_mode).0.is_some_and(|t| t.cycle))
    }
    /// Count ordinary enemies separately from
    /// enemy-side devices. The salt cannon still
    /// belongs to the enemy side for targeting,
    /// area damage and automatic skill conditions.
    pub fn is_field_enemy(&self) -> bool {
        self.enemy.is_some() && !self.fixed_device
    }
    pub fn is_boss(&self) -> bool {
        self.boss
    }
    /// Whether the route itself is flown. It chooses passable tiles and the exit
    /// estimate. Hovering, levitation and groundbind change only the visible motion
    /// (`is_flying`).
    pub(crate) fn flies_route(&self) -> bool {
        self.enemy.as_ref().is_some_and(|enemy| enemy.flying)
    }
    pub fn is_flying(&self) -> bool {
        self.enemy.as_ref().map_or(self.flying_ally, |enemy| {
            (self.flag(Flag::Levitate) && !self.attrs.bound_last)
                || (!self.flag(Flag::Groundbind) && (enemy.flying || self.flag(Flag::Float)))
        })
    }
    #[inline]
    pub fn tile(&self) -> Tile {
        self.fields.presence.tile
    }
    pub fn block_capacity(&self) -> f64 {
        self.s.block
    }
    pub fn hp_ratio(&self) -> f64 {
        if self.s.hp > 0. {
            self.hp() / self.s.hp
        } else {
            0.
        }
    }
    /// Replace the unmodified attack interval and return its former value.
    pub fn replace_base_attack_interval(&mut self, interval: f64) -> f64 {
        let previous = std::mem::replace(&mut self.base.bat, interval);
        self.recalc();
        previous
    }
    pub fn attack_cooldown(&self) -> f64 {
        self.cd.wait.left(self.attack_turn, self.dt())
    }

    #[inline]
    fn cooldown_elapsed(&self) -> bool {
        self.attack_turn >= self.cd.wait.due
    }

    fn wait_for_attack(&mut self, seconds: f64) {
        self.cd.wait = Deadline::after(self.attack_turn, self.dt(), seconds, TIMER_EPS);
    }

    #[inline]
    fn advance_attacks(&mut self, running: bool) -> (bool, bool) {
        let ready = (self.cooldown_elapsed(), self.attack_turn >= self.other_cd.wait.due);
        self.attack_turn += u32::from(running);
        ready
    }
    /// A replacement skill is registered to take the next attack.
    pub fn replacing(&self) -> bool {
        self.replacing
    }
    /// The unit's attack can begin, or began, this frame. A waiting attack is ready on the frame after its cooldown
    /// ran out; one whose cast ends this frame is ready at once. Set on the unit's own turn.
    pub fn attack_ready(&self) -> bool {
        self.ready && self.cooldown_elapsed()
    }
    pub fn start_attack_interval(&mut self) {
        self.set_kit_cooldown(self.interval());
    }
    /// The cast is over, however it ended. One that lasts the whole attack
    /// interval drops a remainder under half a frame, so its interval rounds to the nearest frame.
    #[inline]
    fn end_cast_cooldown(&mut self) {
        let timed = std::mem::take(&mut self.cast_timed);
        if timed && !self.cooldown_elapsed()
            && self.attack_cooldown() < HALF_FRAME
            && (self.cast_seconds - self.interval()).abs() < 1e-6
        {
            self.cd.wait = Deadline::default();
        }
    }
    /// Seconds from one attack to the next, in whole frames, of an attack that casts for `cast` seconds, for the kits
    /// that run such an attack on a clock of their own. `group`: the ability is a group of others.
    pub fn attack_spacing(&self, cast: f64, group: bool) -> f64 {
        let (dt, interval) = (self.dt(), self.interval());
        let end = (cast / dt + 1e-7).round().max(1.);
        let left = interval - end * dt;
        let over = left < TIMER_EPS
            || !group && left < HALF_FRAME && (cast - interval).abs() < 1e-6;
        dt * if over { end } else { ((interval - TIMER_EPS) / dt).ceil() + 1. }
    }
    /// `attack_spacing` of the attack of an enemy that nobody blocks, for a kit whose clock stands at `elapsed`:
    /// endless while that is a frame or more short of the interval, which the spacing never is.
    pub fn free_attack_spacing(&self, elapsed: f64) -> f64 {
        if elapsed < self.interval() - self.dt() {
            return f64::INFINITY;
        }
        let Some(t) = self.enemy_attack_timing() else {
            return self.attack_period();
        };
        let cast = t.swing(self.interval(), self.slow_down()).1;
        let end = (cast / self.dt() + 1e-7).round().max(1.) * self.dt();
        self.attack_spacing(cast, t.group).max(end + 2. * self.dt())
    }
    /// Restarting the full attack interval leaves its
    /// timer responsive to later changes in attack speed.
    /// A reload or other custom delay has its own
    /// duration, and is rescaled again only once the
    /// unit starts its next timed attack.
    pub(crate) fn set_kit_cooldown(&mut self, cd: f64) {
        self.wait_for_attack(cd);
        if self.cd.period > 0. {
            let iv = self.interval();
            self.cd.period = if cd > 0. && cd == iv { iv } else { 0. };
        }
    }
    /// ATK as composed by `recalc` (four layers over the cultivated base, raw value ≥ 0, result ≥ 0), with one more
    /// MULTIPLIER-layer modifier `extra` summed into that layer: `recalc` itself uses `extra` = 0; kits use it for a
    /// modifier that exists for a single attack only, like a talent's next-attack ATK bonus.
    pub fn atk_with_multiplier(&self, extra: f64) -> f64 {
        let cm = self.op.as_ref();
        let base = cultivated(self.base.atk.max(0.), cm.map_or(1., |c| c.cultivate_atk));
        (((base + self.add(Attr::AtkFlat)) * (1. + self.add(Attr::AtkPct) + extra).max(0.)
            + self.add(Attr::AtkFinal))
            * self.mul(Attr::AtkMul))
        .max(0.)
    }
    /// The attack interval to the nearest frame: from one attack to the next when the cast fills the interval, as a
    /// funnel's without a clip does (`attack_spacing`).
    pub fn attack_period(&self) -> f64 {
        // Decimal BAT and speed can put an exact half frame just below the tie.
        crate::math::round(self.interval() / self.dt() + 1e-7).max(1.) * self.dt()
    }

    pub fn interval(&self) -> f64 {
        // Divide base attack time by attack speed as a fraction of 100, clamping speed to 10 through 600.
        self.s.bat * 100. / self.s.aspd.clamp(10., 600.)
    }
    pub fn add(&self, k: Attr) -> f64 {
        self.attrs.sum(k)
    }
    pub fn mul(&self, k: Attr) -> f64 {
        self.attrs.product(k)
    }
    /// Stunned or frozen, but not asleep. The owner of a cast that holds the skill state then leaves that
    /// state.
    pub fn cannot_use_abilities(&self) -> bool {
        self.flag(Flag::Stun)
    }
    #[inline]
    pub fn flag(&self, k: Flag) -> bool {
        let mut mask = 1 << k as u8;
        if matches!(k, Flag::Stun) {
            mask |= 1 << Flag::Sleep as u8;
        }
        self.any_flag(mask)
    }
    pub fn is_block_free(&self) -> bool {
        self.flag(Flag::Unblockable)
            && self.buffs.iter().any(|b| b.key != NO_COMBAT && b.flags["unblockable"] == true)
    }
    /// During deployment the operator can block and gain SP. It can take area damage before it becomes selectable.
    #[inline]
    pub fn is_entering(&self) -> bool {
        self.entrance > 0
    }
    /// Any of a `flag_mask`.
    #[inline]
    fn any_flag(&self, mask: u64) -> bool {
        const ENTERING: u64 = flag_mask([Flag::Disarm, Flag::Untargetable]);
        self.attrs.flags & mask != 0 || mask & ENTERING != 0 && self.is_entering()
    }
    fn recalc(&mut self) {
        let previous_max_hp = self.fields.s.hp;
        self.buff_seq.bump(self.is_enemy());
        self.attrs.rebuild(&self.fields.buffs);
        self.range_dirty = true;
        self.skill_cost_flat = self.attrs.sum(Attr::SpCostFlat);
        self.price_skill();
        let cm = self.op.as_ref();
        let b = &self.base;
        // Add flat bonuses, apply the nonnegative sum of percentage
        // factors, then add final bonuses, multiply final factors and clamp.
        let layers = |base: f64, add: Attr, pct: Attr, fin: Attr, mul: Attr| {
            ((base + self.add(add)) * (1. + self.add(pct)).max(0.) + self.add(fin)) * self.mul(mul)
        };
        // Clamp raw attributes before bonuses and clamp
        // the result again. HP has a minimum of one,
        // movement speed 0.1 and attack speed 20. Resistance
        // ranges from zero to 100 and taunt from minus
        // two to two. Weight is unbounded. Attack
        // interval calculation has its own speed limits.
        let hp = layers(
            cultivated(b.hp.max(1.), cm.map_or(1., |c| c.cultivate_hp)),
            Attr::HpFlat,
            Attr::HpPct,
            Attr::HpFinal,
            Attr::HpMul,
        )
        .max(1.);
        self.fields.s = Stats {
            hp,
            // one composition for ATK: `atk_with_multiplier` (also read by kits for a single-attack MULTIPLIER bonus)
            atk: self.atk_with_multiplier(0.),
            def: layers(
                cultivated(b.def.max(0.), cm.map_or(1., |c| c.cultivate_def)),
                Attr::DefFlat,
                Attr::DefPct,
                Attr::DefFinal,
                Attr::DefMul,
            )
            .max(0.),
            res: layers(
                b.res.clamp(0., 100.),
                Attr::ResFlat,
                Attr::ResPct,
                Attr::ResFinal,
                Attr::ResMul,
            )
            .clamp(0., 100.),
            aspd: layers(
                b.aspd.max(20.),
                Attr::Aspd,
                Attr::AspdPct,
                Attr::AspdFinal,
                Attr::AspdMul,
            )
            .max(if self.flag(Flag::BaseAspdFloor) {
                b.aspd.max(20.)
            } else {
                20.
            }),
            bat: layers(
                b.bat.max(0.),
                Attr::BatFlat,
                Attr::BatPct,
                Attr::BatFinal,
                Attr::BatMul,
            )
            .max(0.),
            // Round integer attributes to the nearest integer, with ties to even.
            block: simcore_model::math::round_half_even(layers(
                b.block.max(0.),
                Attr::BlockCnt,
                Attr::BlockPct,
                Attr::BlockFinal,
                Attr::BlockMul,
            ))
            .max(0.),
            // Even a base movement speed of zero is raised to 0.1.
            // Stationary enemies stay in place because they
            // have no route or wait at their starting tile.
            speed: layers(
                b.speed.max(0.1),
                Attr::MoveFlat,
                Attr::MovePct,
                Attr::MoveFinal,
                Attr::MoveMul,
            )
            .max(0.1)
            .max(self.move_speed_floor),
            regen: ((b.regen.max(0.) + self.add(Attr::HpRegen)).max(0.)
                + self.add(Attr::HpRegenRatio).clamp(0., 1.) * hp)
                * self.mul(Attr::HpRegenMul),
            sp_rate: layers(
                b.sp_rate.max(0.),
                Attr::SpRecoveryFlat,
                Attr::SpRecoveryPct,
                Attr::SpRecoveryFinal,
                Attr::SpRecoveryMul,
            )
            .max(0.),
            taunt: (b.taunt.clamp(-2., 2.)
                + self.add(Attr::Taunt)
                + if self.flag(Flag::Taunt) { 1. } else { 0. })
            .clamp(-2., 2.),
        };
        self.regen_elapsed = if self.s.regen > 0. {
            self.regen_elapsed.min(self.s.regen.recip())
        } else {
            0.
        };
        self.rescale_hp(previous_max_hp);
        self.reperiod_cooldown();
    }
    /// An interval change preserves the fraction of
    /// the current attack cooldown already completed.
    /// Apply the remaining fraction to the new
    /// period for an attack whose cast has started.
    fn reperiod_cooldown(&mut self) {
        let running = |c: &Cooldown| c.period > 0. && self.attack_turn < c.wait.due;
        if !running(&self.cd) && !running(&self.other_cd) {
            return;
        }
        let (iv, dt) = (self.interval(), self.dt());
        for clock in [&mut self.cd, &mut self.other_cd] {
            if running(clock) && (iv - clock.period).abs() > 1e-12 {
                let left = clock.wait.left(self.attack_turn, dt);
                let progress = (1. - left / clock.period).clamp(0., 1.);
                clock.wait = Deadline::after(self.attack_turn, dt, iv - progress * iv, TIMER_EPS);
                clock.period = iv;
            }
        }
    }
    /// Preserve a living unit's HP fraction
    /// whenever its maximum changes. Divide
    /// by the old maximum before multiplying
    /// by the new one and clamp to the new
    /// bounds. Apply each change immediately,
    /// including multiple changes in one frame.
    fn rescale_hp(&self, previous_max_hp: f64) {
        let max = self.s.hp;
        if self.alive && previous_max_hp > 0. && (previous_max_hp - max).abs() > 1e-9 {
            self.put_hp((self.hp.get() / previous_max_hp * max).clamp(0., max));
        }
    }
    pub fn set_current_hp(&mut self, hp: f64) {
        self.put_hp(hp.clamp(0., self.s.hp));
    }
    pub fn set_full(&mut self) {
        self.set_current_hp(self.s.hp);
    }
    pub fn clear_status(&mut self, status: Status) {
        while let Some(at) = self.buffs.iter().position(|b| b.status_key() == status.key()) {
            self.remove_buff_at(Some(at));
        }
    }
    /// Whether `source`'s own `status` (`StatusEvent::own`) is on the unit.
    pub fn has_status_of(&self, status: Status, source: usize) -> bool {
        self.buff(&StatusEvent::own_key(status, Some(source))).is_some()
    }
    /// Allocate an identity before insertion when a handler also stores it in its own state.
    pub fn assign_buff_seq(&self, buff: &mut Buff) -> u64 {
        if buff.seq == 0 {
            buff.seq = self.buff_seq.last.get() + 1;
            self.buff_seq.last.set(buff.seq);
        }
        buff.seq
    }

    /// Reapplying the same terrain modifiers has the timing effect of put,
    /// without cloning the buff or replacing its clock.
    pub fn reapply_terrain(&mut self, key: &str, duration: f64) -> bool {
        if !self.refresh_duration(key, duration) {
            return false;
        }
        self.reperiod_cooldown();
        true
    }

    /// Extend a held buff to the longer remaining time. Its modifiers stay in place, so attack speed
    /// and base attack time need no refresh.
    fn refresh_duration(&mut self, key: &str, duration: f64) -> bool {
        let Some(at) = self.buff_index(key) else {
            return false;
        };
        let held = &mut self.fields.buffs[at];
        let left = held.left.max(duration);
        let permanent = held.left.is_finite() && !left.is_finite();
        held.left = left;
        if permanent {
            // Duration affects the timed work list and permanent range only.
            self.attrs.rebuild(&self.fields.buffs);
            self.range_dirty = true;
        }
        true
    }

    /// A held `key` keeps its source, values and clock whoever reapplies it, and only its time is filled up.
    pub fn put_or_extend(&mut self, buff: Buff) {
        if !self.refresh_duration(&buff.key, buff.left) {
            self.put(buff);
        }
    }

    /// Renew a keyed periodic effect without moving its next pulse. The new payload can refresh its snapshot.
    pub fn extend_periodic(&mut self, mut buff: Buff) {
        if let Some(old) = self.buffs.iter().find(|held| held.key == buff.key)
            && let (Some(clock), Some(next)) = (&old.ticker, &mut buff.ticker)
        {
            buff.seq = old.seq;
            buff.left = buff.left.max(old.left);
            next.inherit_phase(clock);
        }
        self.put(buff);
    }

    /// Add a buff: replace a live instance in place, or apply the configured refresh rule.
    pub fn put(&mut self, mut buff: Buff) {
        let mut index = if buff.seq == 0 {
            self.assign_buff_seq(&mut buff);
            None
        } else {
            self.buffs.iter().position(|held| held.seq == buff.seq)
        };
        if index.is_none() {
            let held = if self.may_hold(&buff.key) { &self.buffs[..] } else { &[] };
            let mut matching = held
                .iter()
                .enumerate()
                .filter(|(_, held)| held.key == buff.key);
            if let Some(limit) = buff.independent_limit {
                if matching.clone().count() >= limit.max(1) {
                    let oldest = matching.min_by_key(|(_, held)| held.seq).map(|(i, _)| i);
                    self.remove_buff_at(oldest);
                }
            } else {
                index = matching.next().map(|(i, _)| i);
            }
        }
        self.store_buff(buff, index);
    }

    /// `put` of a lasting buff of one or two numbers that its aura gives again and again: held unchanged, it only
    /// takes a new place in the order of buffs.
    pub fn renew_stats<const N: usize>(
        &mut self,
        key: &str,
        source: Option<usize>,
        persist: bool,
        stats: [(Attr, f64); N],
    ) {
        if let Some(at) = self.buff_index(key)
            && self.attrs.buff_count as usize == self.buffs.len()
        {
            let seq = self.buff_seq.last.get() + 1;
            let held = &mut self.fields.buffs[at];
            if held.source == source && held.persist == persist && held.compiled.is(stats) {
                held.seq = seq;
                self.buff_seq.last.set(seq);
                self.reperiod_cooldown();
                return;
            }
        }
        let mut buff = Buff::stats(key, stats);
        buff.source = source;
        buff.persist = persist;
        self.put(buff);
    }

    fn store_buff(&mut self, mut buff: Buff, index: Option<usize>) {
        buff.compiled = attributes::Compiled::read(&buff, &mut self.fault);
        if self.fault.is_some() {
            self.buff_seq.invalid.set(true);
        }
        // The new identity, source, clock and callbacks still replace the
        // old instance. Reuse only the result of folding the same inputs.
        let unchanged = if let Some(index) = index {
            let same = self.attrs.buff_count as usize == self.fields.buffs.len()
                && self.fields.buffs[index].stacks == buff.stacks
                && Attributes::same_contribution(&self.fields.buffs[index], &buff);
            self.fields.buffs[index] = buff;
            same
        } else {
            self.fields.buffs.push(buff);
            false
        };
        if unchanged {
            self.reperiod_cooldown();
        } else {
            self.recalc();
        }
    }

    /// Left the battle for good: its end-of-frame handlers run one last time, then go.
    pub fn is_removed(&self) -> bool {
        self.removed
    }

    pub fn remove(&mut self, key: &str) {
        let index = self.buff_index(key);
        self.remove_buff_at(index);
    }

    /// False when no buff held has this key: most lookups ask about a unit without the effect.
    #[inline]
    fn may_hold(&self, key: &str) -> bool {
        self.holds_any(attributes::key_bit(key))
    }

    /// `may_hold` for a `key_bit` worked out before.
    #[inline]
    fn holds_any(&self, bits: u64) -> bool {
        self.attrs.keys & bits != 0
    }

    #[inline]
    fn buff_index(&self, key: &str) -> Option<usize> {
        if !self.may_hold(key) {
            return None;
        }
        self.buffs.iter().position(|buff| buff.key == key)
    }

    /// The first buff held under `key`.
    #[inline]
    pub fn buff(&self, key: &str) -> Option<&Buff> {
        self.buff_index(key).map(|at| &self.buffs[at])
    }

    /// Remove this single instance.
    pub fn remove_by_seq(&mut self, seq: u64) {
        let index = self.buffs.iter().position(|buff| buff.seq == seq);
        self.remove_buff_at(index);
    }

    fn remove_buff_at(&mut self, index: Option<usize>) {
        if let Some(index) = index {
            let gone = self.fields.buffs.remove(index);
            self.recalc();
            if gone.flags["burstLock"] == true {
                self.reset_element_gauges();
            }
        }
    }
    fn ready(&self, k: &SkillContent, time: f64) -> bool {
        self.charges > 0
            && !self.active
            && !self.flag(Flag::Silence)
            && (k.usable_in_abnormal_state || !self.flag(Flag::Stun))
            && !(k.manual && time < self.op_ready - 1e-9)
    }
}

fn compile_spawn_route(grid: &Grid, route: &RouteRow, start: Tile) -> SimResult<Route> {
    let clamp = |p: Tile| {
        (
            p.0.clamp(grid.rect[0], grid.rect[1]),
            p.1.clamp(grid.rect[2], grid.rect[3]),
        )
    };
    let mut legs = Vec::with_capacity(route.checkpoints.len() + 1);
    for cp in &route.checkpoints {
        legs.push(match cp.step {
            Step::Move => {
                let mut point =
                    MoveCheckpoint::new(whole_tile(cp.place)?, cp.reach_offset, cp.reach_distance);
                point.always_check = cp.always_check || route.always_check;
                Leg::Move(point, false)
            }
            Step::Wait => Leg::Wait(cp.time),
            Step::Disappear => Leg::Hide,
            Step::Appear => Leg::Appear(clamp(whole_tile(cp.place)?)),
        });
    }
    // One that only waits where it starts, for longer than any battle, may stand between tiles; the distance left is
    // measured to that very point.
    let stays = matches!(legs.as_slice(), [Leg::Wait(seconds)] if *seconds >= MAX_BATTLE_SECONDS);
    let stationary_end = match route.end {
        Some((row, col)) if stays && route.start == route.end => Some((
            row.clamp(f64::from(grid.rect[0]), f64::from(grid.rect[1])),
            col.clamp(f64::from(grid.rect[2]), f64::from(grid.rect[3])),
        )),
        _ => None,
    };
    let end_tile = match stationary_end {
        Some((row, col)) => (row as i32, col as i32),
        None => clamp(whole_tile(route.end)?),
    };
    legs.push(Leg::Move(MoveCheckpoint::new(end_tile, route.end_offset, 0.), true));
    Ok(Route {
        legs,
        start,
        cursor_offset: route.cursor_offset,
        spawn_random: route.spawn_random,
        // It has no exit where it stands.
        visit_every_checkpoint: route.visit_every_checkpoint || stays,
        has_checkpoints: !route.checkpoints.is_empty(),
        patrol: route.patrol,
        stationary_end,
        ..Default::default()
    })
}

#[derive(Debug)]
struct Spawn {
    at: f64,
    input: Rc<Value>,
    def: Rc<EnemyDef>,
    children: wave_runtime::Children,
    route: Route,
    counted: bool,
}
enum ShotImpact {
    Attack {
        id: u64,
        damage: attacks::FlyingAttack,
        on_hit: Option<attacks::ShotAction>,
    },
    Skill {
        id: u64,
        on_hit: hooks::ProjectileOnHit,
        sweep: Option<Sweep>,
    },
}
struct Shot {
    source: Option<usize>,
    removable: bool,
    hit_dead: bool,
    tx: f64,
    ty: f64,
    a: usize,
    target: Option<usize>,
    seq: u32,
    x: f64,
    y: f64,
    speed: f64,
    /// Scale both movement and elapsed projectile time by speed relative to launch speed.
    /// Slowing a projectile extends its lifetime while preserving its range.
    base_speed: f64,
    age: f64,
    max_age: f64,
    impact: ShotImpact,
    /// The deployment that fired it, without which the projectile vanishes.
    bound: Option<u32>,
    /// A projectile starts moving one frame after launch.
    launched: u32,
    linger: f64,
    landed: bool,
}
/// unit at most once. The hit outcome determines whether the projectile continues.
struct Sweep {
    radius: f64,
    hit: Vec<usize>,
    on_meet: hooks::ProjectileMeet,
}
// HP pool of a boss shared between fields.
struct BossPool {
    max_hp: f64,
    hp: f64,
    /// In co-op the shared pool stands apart from the leader's own HP. Alone, the pool is the leader's own HP, which a
    /// change of its maximum scales.
    shared: bool,
}

impl BossPool {
    fn hp(&self) -> f64 {
        self.hp
    }

    /// What `amount` off a leader of `max_hp` takes from the pool.
    fn share(&self, amount: f64, max_hp: f64) -> f64 {
        if self.shared { amount } else { amount * self.max_hp / max_hp }
    }

    fn damage(&mut self, amount: f64) -> f64 {
        let before = self.hp;
        if before > 0. && amount.is_finite() && amount > 0. {
            self.hp -= if before - amount < 1. { before } else { amount };
        }
        (before - self.hp).max(0.)
    }

    fn sync_actor(&self, actor: &mut Actor) {
        if actor.base.hp != self.max_hp {
            actor.base.hp = self.max_hp;
            actor.recalc();
        }
        actor.set_current_hp(actor.s.hp * (self.hp() / self.max_hp).min(1.));
    }
}

struct FinalPhase {
    pool: Option<BossPool>,
}

pub struct Battle {
    /// While an attack's heal lands (land_heal): whether the skill sent it, as it was when it left.
    heal_shot_skill: Option<bool>,
    buff_seq: Rc<Shared>,
    buff_snapshot: Vec<u64>,
    /// The automatic-cast poll's unit list, reused between polls.
    poll_units: Vec<usize>,
    seat_deployments: Vec<SeatDeployments>,
    summon_cards: Vec<SummonCard>,
    selected_summon_cards: Vec<Option<usize>>,
    /// A begin animation may be under way (set when one is entered, cleared by a begin_pass that finds none): the
    /// pass skips its scan otherwise.
    begin_pending: bool,
    /// Operators' wind-ups by actor index (Actor::windup_on says which are set).
    windups: Vec<Option<Windup>>,
    block_walks: Vec<movement::BlockWalk>,
    /// Enemies off balance, and the pulls at work.
    unbalanced: Vec<usize>,
    pulls: Vec<displacement::PullLink>,
    final_phase: Option<FinalPhase>,
    field: TeamField,
    unite: bool,
    fault: Option<String>,
    registry: Registry,
    hooks: hooks::Hooks,
    retired_owners: Vec<usize>,
    stage_rules: Box<dyn StageRules>,
    stage_has_pulses: bool,
    actors: Vec<Actor>,
    n_ops: usize,
    roster: team_field::Roster,
    acting_allies: Vec<usize>,
    turn_order: Vec<(i64, usize, u32)>,
    turn_seq: u32,
    // Opening allies keep their prefix slots. Later actors leave this list
    // when down and re-enter at their original encounter index on redeploy.
    frame_order: Vec<usize>,
    wave_tick_actors: Vec<usize>,
    boss_actors: Vec<usize>,
    /// Effect records for characters that land after the opening roster.
    landing_data: Option<Arc<Value>>,
    devices: Vec<Actor>,
    seq: u32,
    grid: Grid,
    ground_flow: bool,
    steering_enabled: bool,
    queue: VecDeque<Spawn>,
    shots: Vec<Shot>,
    // Impacts resolve after all projectiles have advanced, in original launch order.
    arrivals: Vec<Shot>,
    next_skill_shot: u64,
    killed_in_total: u32,
    leaked_in_total: u32,
    content: ContentState,
    timers: Vec<Timer>,
    next_timer: f64,
    due_timers: Vec<Timer>,
    timer_seq: u64,
    pub tick: u32,
    pub result: Option<Value>,
    rng: Rng,
    time_limit: f64,
    owner: String,
    total: u32,
    killed: u32,
    leaked: u32,
    leaks: Vec<Value>,
    /// The unit whose own skill a hit may start right now, that hit's HP loss still to come.
    opened_by_hit: Option<usize>,
    lp_loss: f64,
    match_events: Option<Vec<Value>>,
    unspawned: Vec<Value>,
    deaths: u32,
    coins: f64,
    damage: f64,
    heal: f64,
    dp: f64,
    dp_rate: f64,
    dp_max: f64,
    start_cool: f64,
    lead_in: f64,
    bottom_up: bool,
    effects: PlayerEffects,
    buckets: targeting::TileIndex,
    enemy_grid: targeting::TileIndex,
    registered_ally_targets: Vec<usize>,
    before_attack: bool,
}
pub type LoadEffects =
    fn(&Value, &Value, &[Arc<UnitRow>], bool) -> Result<PlayerEffects, String>;
/// Effects for one character that lands after the opening roster: battle, unit, player, input, data, layer gains.
pub type Land =
    fn(&mut Battle, usize, &Value, &Value, &Value, bool) -> SimResult<()>;

pub type LoadStage = fn(DeviceOwners, &Value, &Grid) -> Result<Box<dyn StageRules>, String>;

#[derive(Clone, Copy)]
pub struct Registry {
    pub unit: LoadUnit,
    pub unit_hooks: fn(&mut hooks::Hooks),
    pub effects: LoadEffects,
    pub effect_hooks: fn(&mut hooks::Hooks),
    pub land: Option<Land>,
    pub waves: wave_runtime::WaveRegistry,
    pub stage: LoadStage,
}

impl Battle {
    pub fn battlefield(&self) -> &Grid {
        &self.grid
    }
    #[inline]
    pub fn actors(&self) -> &[Actor] {
        &self.actors
    }
    #[inline]
    pub fn actor_mut(&mut self, index: usize) -> &mut Actor {
        &mut self.actors[index]
    }
    pub fn effects(&self) -> &PlayerEffects {
        &self.effects
    }
    pub fn effects_mut(&mut self) -> &mut PlayerEffects {
        &mut self.effects
    }
    pub fn frame(&self) -> Frame {
        self.buff_seq.frame.get()
    }
    /// Seconds of one frame: 1/30, or 0.05 in a leader fight.
    pub fn dt(&self) -> f64 {
        self.frame().seconds
    }
    /// Seconds until the wave schedule and automatic skill checks start. Operators gain SP during this lead-in.
    pub fn lead_in(&self) -> f64 {
        self.lead_in
    }
    pub fn rng_draw(&mut self) -> f64 {
        self.rng.draw()
    }
    pub fn player_ids(&self) -> impl Iterator<Item = &str> {
        self.field.players.iter().map(|p| p.id.as_str())
    }

    pub fn with_registry(
        registry: Registry,
        spec: &Value,
        data: &Value,
        effect: &Value,
    ) -> SimResult<Self> {
        Self::from_input(
            registry,
            &crate::spec_check::decode(spec)?,
            &FieldRows::from_value(data)?,
            &Arc::new(effect.clone()),
        )
    }

    pub fn from_input(
        registry: Registry,
        spec: &BattleInput,
        data: &FieldRows,
        effect: &Arc<Value>,
    ) -> SimResult<Self> {
        // Callers of the extension API can inject arbitrary kits from callbacks.
        Self::build_field(registry, spec, data, effect, None)
    }

    /// Only for a sealed battle. Its pack and the active season must describe
    /// every potential entrant, including replacements and map summons.
    pub fn from_closed_roster(
        registry: Registry,
        spec: &BattleInput,
        data: &FieldRows,
        effect: &Arc<Value>,
    ) -> SimResult<Self> {
        let kits = hooks::field_kits(data);
        Self::build_field(registry, spec, data, effect, Some(kits))
    }

    fn build_field(
        registry: Registry,
        spec: &BattleInput,
        data: &FieldRows,
        effect: &Arc<Value>,
        kits: Option<Vec<u64>>,
    ) -> SimResult<Self> {
        if !list(&data.stage["terrain"]).is_empty() && list(&data.stage["tileTerrain"]).len() != 399
        {
            return Err("missing tile terrain".into());
        }
        let mut grid = Grid::for_stage(spec.rect, &data.stage)?;
        grid.load_enemy_starts(list(&data.stage["tileSpecialByCell"]));
        let final_field = spec.kind.is_final();
        let owners = DeviceOwners {
            players: spec.players,
            final_field,
            // Input validation rejects a top-level deviceOverrides.
            global: &Value::Null,
        };
        let stage_rules = (registry.stage)(owners, &data.stage, &grid)?;
        let boss_portal_pickup = final_field
            && match &data.stage["bossPortalPickup"] {
                Value::Bool(enabled) => *enabled,
                // Without the field, the pickup follows the teleport tile marks.
                Value::Null => list(&data.stage["tileSpecialByCell"])
                    .iter()
                    .any(|tile| matches!(tile.as_str(), Some("telin" | "telout"))),
                _ => return Err("invalid bossPortalPickup".into()),
            };
        if let Some(special) = list(&data.stage["tileSpecial"]).iter().find(|v| {
            *v != "start"
                && *v != "end"
                && !list(&data.stage["terrain"]).contains(v)
                && !(boss_portal_pickup && matches!(v.as_str(), Some("telin" | "telout")))
        }) {
            return Err(format!("special tile {special}"));
        }
        if !data.stage["tileKeys"].is_array() || !data.stage["tileSpecial"].is_array() {
            return Err("stage description missing".into());
        }
        let mut devices = vec![];
        let mut stage_enemies = vec![];
        for d in list(&data.stage["devices"]) {
            // Inactive devices can only be switched on by overrides, which the input check refuses.
            if d["active"] != true {
                continue;
            }
            let (role, key) = (
                d["role"].as_str().unwrap_or(""),
                d["key"].as_str().unwrap_or(""),
            );
            let inside = d["inRect"] == true;
            match (role, key) {
                ("crate", _) | (_, "trap_1105_accrate") => {
                    if inside {
                        let p = (num(d, "row", 0.) as i32, num(d, "col", 0.) as i32);
                        if !grid.combat_tile(p) {
                            continue;
                        }
                        let device = Actor::new(
                            d["key"].as_str().ok_or("device key")?.into(),
                            p,
                            Stats {
                                hp: if d["key"] == "trap_1105_accrate" {
                                    100.
                                } else {
                                    Some(num(&d["stats"], "maxHp", 100.))
                                        .filter(|hp| hp.is_finite() && *hp > 0.)
                                        .unwrap_or(100.)
                                },
                                aspd: 100.,
                                bat: 1.,
                                block: 99.,
                                taunt: -1.,
                                ..Default::default()
                            },
                        );
                        devices.push(device);
                    }
                }
                ("platform" | "mound", _) => {
                    if inside {
                        let p = tile(&json!([d["row"], d["col"]]))?;
                        if grid.combat_tile(p) {
                            grid.set_platform(p);
                        }
                    }
                }
                ("blower", _) if d["reach"] != true || d["raw"]["rangeTiles"].is_array() => {}
                // 盐坨子炮: an enemy-side unit built from the stage's device record (see wave_runtime::StageEnemies).
                // Without the record there is no cannon.
                (_, wave_runtime::SALT_CANNON) => {
                    if let Some(cannon) = wave_runtime::salt_cannon(d, &grid)? {
                        stage_enemies.push(cannon);
                    }
                }
                // Allowed but without effect here: they only feed tile terrain, which is refused above.
                ("coldWind" | "mireController" | "tideController", _) => {}
                _ => return Err(format!("stage device {role} {key}")),
            }
        }
        let mut field = TeamField::from_input(spec)?;
        let shared = field.players.len() > 1;
        let mut actors = vec![];
        let mut cards = token_content::BoardCards::default();
        let buff_seq = Rc::new(Shared::default());
        buff_seq.audited.set(cfg!(debug_assertions));
        buff_seq.frame.set(wave_runtime::battle_frame(spec));
        let mut primary_effects = PlayerEffects::default();
        let mut effects_use_ground_paths = false;

        for (slot, (player, pl)) in field.players.iter_mut().zip(spec.players).enumerate() {
            player.load_bench(pl, data.bench.get(slot).map_or(&[], Vec::as_slice), effect, registry.unit)?;
            let first_actor = actors.len();
            player.roster_start = first_actor;
            let rows = data.units.get(slot).map_or(&[][..], Vec::as_slice);
            let mut static_buffs = (registry.effects)(pl, effect, rows, spec.layer_gains)?;
            effects_use_ground_paths |= static_buffs.uses_ground_path_tiles;
            if shared && !static_buffs.supports_shared_field() {
                return Err(format!(
                    "unsupported per-player runtime effects for {}",
                    player.id
                ));
            }
            for (i, input) in list(&pl["units"]).iter().enumerate() {
                if spec.kind != BattleKind::Unite && !input["carryState"].is_null() {
                    return Err(format!("unit carry {}", input["chessId"]));
                }
                let r = rows.get(i).ok_or("missing loadout")?;
                let content = if input["kind"] == "token" {
                    "none"
                } else {
                    "full"
                };
                let c = Rc::new(unit_content(registry.unit, r, content)?);
                let p = (num(input, "row", 0.) as i32, num(input, "col", 0.) as i32);
                let (p, dir) = player.map_unit(
                    p,
                    input["dir"].as_str().unwrap_or("RIGHT"),
                    input["abs"] == true,
                );
                if grid.inside(p) && !grid.combat_tile(p) {
                    return Err(format!("unit on prep slot {p:?}"));
                }
                let mut u = Actor::from_unit_base(c, p, r.name.clone());
                u.fields.presence.join(&buff_seq, false);
                if input["kind"] != "token" {
                    u.fields.bonds = r.bonds.clone().unwrap_or_else(|| {
                        let id = input["chessId"].as_str().unwrap_or("");
                        list(&effect["units"][id]["synergies"])
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    });
                    u.apply_equipment_bonds(input, effect);
                }
                u.uid = input["uid"].clone();
                u.defer_deploy = input["isInBattle"] == false;
                u.fields.dir = dir.into();
                u.field_owner = Some(slot);
                u.carry = CarryState::parse(&input["carryState"])?;
                if let Some(init) = u.op.as_ref().and_then(|c| c.init_actor_state) {
                    init(&mut u.fields.content);
                }
                actors.push(u);
            }
            // Late garrisons can expand the buff table without extending the starting roster.
            player.roster_end = actors.len();
            let roster = &mut actors[first_actor..];
            // Kits are set up in roster order before static effects are installed.
            for i in 0..roster.len() {
                let Some(c) = roster[i].op.clone() else {
                    continue;
                };
                roster[i].install_initial_trait(&c);
                for t in &c.talents {
                    if let Talent::Permanent { key, mods } = t {
                        roster[i].put_permanent(key, mods, None);
                    }
                }
            }
            for (u, buffs) in roster.iter_mut().zip(&static_buffs.buffs) {
                for f in buffs {
                    let mut b = Buff::new(&f.key, f.mods.clone());
                    b.flags = f.flags.clone();
                    b.persist = true;
                    u.put(b);
                }
            }
            token_content::attach(
                roster,
                list(&pl["units"]),
                rows,
            )?;
            for actor in roster.iter_mut() {
                if let Some(owner) = actor.token.as_mut().and_then(|token| token.owner.as_mut()) {
                    *owner += first_actor;
                }
            }
            cards.attach(first_actor, roster, rows);
            if slot == 0 {
                primary_effects = static_buffs;
            } else {
                primary_effects.append_shared_hit_effects(&mut static_buffs, first_actor);
                player.effects = Some(static_buffs);
            }
        }
        field.settle_decks(&mut actors);
        let mut content = ContentState::default();
        if !stage_enemies.is_empty() {
            content.insert(wave_runtime::StageEnemies(stage_enemies));
        }
        content.insert(wave_runtime::LevelBranches(data.boss_branches.clone()));
        if final_field {
            wave_runtime::prepare_boss_spawns(&mut content, spec, data);
        }
        if effects_use_ground_paths || actors.iter().any(Actor::uses_ground_path_tiles) {
            token_content::prepare_routes(&mut content, spec.spawns, &data.routes)?;
        }

        let mut queue = vec![];
        let mut total = 0;
        /// The spawns of a wave repeat a few enemies.
        struct KnownEnemy<'a> {
            input: &'a Value,
            boss: bool,
            def: Rc<EnemyDef>,
            children: wave_runtime::Children,
        }
        let mut known = Vec::<KnownEnemy>::new();
        for (row, input) in spec.spawns.iter().enumerate() {
            let mods = wave_runtime::child_mods(input, &content);
            let boss = input["tag"] == "boss";
            let same = known.iter().find(|k: &&KnownEnemy| {
                k.input["enemyKey"] == input["enemyKey"]
                    && k.boss == boss
                    && same_record(&k.input["mods"], &input["mods"])
            });
            let (d, children) = match same {
                Some(k) => (k.def.clone(), k.children.clone()),
                None => {
                    let d = Rc::new(data.enemies.enemy(
                        input["enemyKey"].as_str().ok_or("missing enemy key")?,
                        spec.enemy_overrides,
                        &input["mods"],
                        registry.waves.read_ability,
                    )?);
                    let children = wave_runtime::prepare_children(
                        &d,
                        &data.enemies,
                        spec.enemy_overrides,
                        &mods,
                        registry.waves,
                        &mut Vec::new(),
                    )?;
                    known.push(KnownEnemy {
                        input,
                        boss,
                        def: d.clone(),
                        children: children.clone(),
                    });
                    (d, children)
                }
            };
            let route = data
                .explicit_routes
                .get(row)
                .and_then(Option::as_ref)
                .or_else(|| data.routes.get(num(input, "routeIndex", 0.) as usize))
                .or_else(|| data.routes.first())
                .ok_or("expected tile")?;
            let start = if input["pos"].is_array() {
                tile(&input["pos"])?
            } else {
                whole_tile(route.start)?
            };
            let mut route = compile_spawn_route(&grid, route, start)?;
            if d.ability.is_some() {
                let raw_route = if input["route"].is_object() {
                    &input["route"]
                } else {
                    spec.routes
                        .get(num(input, "routeIndex", 0.) as usize)
                        .or_else(|| spec.routes.first())
                        .unwrap_or(&Value::Null)
                };
                route.patrol |= list(&raw_route["steps"])
                    .iter()
                    .any(|step| step["t"] == "patrol");
            }
            let counted = wave_runtime::spawn_counts(input, d.not_count_in_total);
            let count = num(input, "count", 1.)
                .floor()
                .clamp(1., wave_runtime::MAX_ALIVE_ENEMIES as f64) as usize;
            let mut delay = num(input, "time", 0.) as f32;
            let interval = num(input, "interval", 0.) as f32;
            // Repeated spawns share the immutable wave row. Each actor still
            // owns its route cursor, health and runtime effects.
            let input = Rc::new(input.clone());
            if counted {
                total += count as u32;
                let owner = field.spawn_owner(&input, f64::from(start.1));
                field.players[owner].settlement.total += count as u32;
            }
            queue.reserve(count);
            for _ in 0..count {
                queue.push(Spawn {
                    at: f64::from(delay),
                    input: Rc::clone(&input),
                    def: d.clone(),
                    children: children.clone(),
                    route: route.clone(),
                    counted,
                });
                delay += interval;
            }
        }
        // A joint defence sets its pieces down first and has no window to wait out; its spec counts from the last
        // drop.
        let drops = if spec.kind == BattleKind::Unite && spec.lead_in > 0. {
            field
                .initial_deployment_order(&actors, data.stage["bottomUp"] == true)
                .len()
        } else {
            0
        };
        let frame = wave_runtime::battle_frame(spec);
        let landing = drops as f64 * f64::from(frame.wait(DROP_INTERVAL)) * frame.seconds;
        let lead_in = spec.lead_in.max(0.) + landing;
        wave_runtime::schedule_fragment(spec, lead_in, &mut queue);
        let n_ops = actors.len();
        actors.reserve(queue.len().min(wave_runtime::MAX_ALIVE_ENEMIES));
        // Names the core gives no meaning are refused before the battle starts wherever they are static.
        for a in &actors {
            if let Some(fault) = &a.fault {
                return Err(format!("unsupported {fault} on {}", a.key));
            }
            let Some(c) = &a.op else { continue };
            let mut named: Vec<&Mods> = vec![];
            if let Some(k) = &c.skill {
                named.push(&k.mods);
            }
            // Permanent talents already went through Actor::put, including buff-local mods.
            for t in &c.talents {
                if let Talent::RosterPermanent { mods, .. }
                | Talent::WhileDeployed { mods, .. }
                | Talent::WhileBlocking { mods, .. }
                | Talent::AfterDeployment { mods, .. } = t
                {
                    named.push(mods);
                }
            }
            if let Some((name, _)) = named.into_iter().flatten().find(|(name, _)| {
                !MOD_KEYS.contains(&name.as_str()) && !BUFF_LOCAL_MODS.contains(&name.as_str())
            }) {
                return Err(format!("unsupported modifier {name} on {}", a.key));
            }
        }
        map_units::prepare(
            &mut content,
            registry.unit,
            spec.players,
            data,
            effect,
            &field,
            &grid,
        )?;
        let bench = field.has_bench();
        let mut map_owners = map_units::owners(&content).peekable();
        let landing_data = (bench || map_owners.peek().is_some())
            .then(|| effect.clone());
        for seat in map_owners {
            field.players[seat].landing_player = Some(Rc::new(spec.players[seat].clone()));
        }
        let seat_deployments = deployment_poll::board_seats(&field, &actors, spec.players);
        let mut battle = Self {
            buff_seq,
            buff_snapshot: Vec::new(),
            poll_units: Vec::with_capacity(n_ops),
            seat_deployments,
            summon_cards: cards.cards,
            selected_summon_cards: cards.selected,
            begin_pending: false,
            windups: Vec::new(),
            block_walks: Vec::new(),
            unbalanced: Vec::new(),
            pulls: Vec::new(),
            final_phase: final_field.then(|| FinalPhase {
                pool: spec.pool.map(|(hp, max_hp)| BossPool {
                    hp,
                    max_hp,
                    shared: spec.mode.as_str().is_some_and(|mode| mode.starts_with("mode_multi")),
                }),
            }),
            fault: None,
            registry,
            hooks: hooks::Hooks::build(registry.unit_hooks, registry.effect_hooks, kits),
            retired_owners: Vec::new(),
            effects: primary_effects,
            turn_order: Vec::new(),
            turn_seq: 0,
            frame_order: (0..n_ops).collect(),
            roster: team_field::Roster::opening(&actors),
            actors,
            n_ops,
            acting_allies: Vec::with_capacity(n_ops),
            wave_tick_actors: Vec::new(),
            boss_actors: Vec::new(),
            landing_data,
            devices,
            stage_has_pulses: stage_rules.has_pulses(),
            stage_rules,
            grid,
            ground_flow: data.stage["steeringEnabled"].is_boolean(),
            steering_enabled: data.stage["steeringEnabled"] == true,
            queue: queue.into(),
            seq: 0,
            shots: vec![],
            arrivals: vec![],
            next_skill_shot: 0,
            killed_in_total: 0,
            leaked_in_total: 0,
            content,
            timers: vec![],
            next_timer: f64::INFINITY,
            due_timers: vec![],
            timer_seq: 0,
            tick: 0,
            result: None,
            rng: Rng::new(spec.seed),
            time_limit: spec.time_limit,
            heal_shot_skill: None,
            owner: field.players[0].id.clone(),
            field,
            unite: spec.kind == BattleKind::Unite,
            total,
            killed: 0,
            leaked: 0,
            leaks: vec![],
            opened_by_hit: None,
            lp_loss: 0.,
            match_events: None,
            unspawned: vec![],
            deaths: 0,
            coins: 0.,
            damage: 0.,
            heal: 0.,
            dp: spec.dp_init,
            dp_rate: spec.dp_rate,
            dp_max: spec.dp_max,
            start_cool: spec.start_cool + landing,
            lead_in,
            bottom_up: data.stage["bottomUp"] == true,
            buckets: targeting::TileIndex::new(),
            enemy_grid: targeting::TileIndex::new(),
            registered_ally_targets: Vec::new(),
            before_attack: false,
        };
        for (i, actor) in battle.actors.iter().enumerate() {
            battle.hooks.on_skill_tick.bind(i, actor);
        }
        battle.install_field_accounting();
        battle.on_roster_setup();
        battle.schedule_second_leader();
        Ok(battle)
    }

    fn boss_pool(&self) -> Option<&BossPool> {
        self.final_phase.as_ref()?.pool.as_ref()
    }

    fn sync_bosses(&mut self) {
        if self.boss_pool().is_none() {
            return;
        }
        // Spawn tags are immutable. Mid-frame deaths can append new actors.
        for at in 0..self.boss_actors.len() {
            let actor = self.boss_actors[at];
            let unit = &mut self.actors[actor];
            if unit.alive {
                let Some(pool) = self
                    .final_phase
                    .as_ref()
                    .and_then(|phase| phase.pool.as_ref())
                else {
                    return;
                };
                pool.sync_actor(unit);
                if pool.hp() == 0. {
                    self.kill(actor, None);
                }
            }
        }
    }

    pub fn time(&self) -> f64 {
        self.tick as f64 * self.dt()
    }
    pub fn dump(&self) -> Value {
        let kill_temp_layers = self
            .effects
            .state
            .get::<BleedSynergy>()
            .map_or(0., |bleed| bleed.kill_temp_layers);
        let actors=self.actors.iter().enumerate().map(|(i,a)|json!({
 "id":i+1,"defId":a.key,"uid":a.uid,"x":a.x,"y":a.y,"dir":a.dir,"hp":a.hp.get(),"alive":a.alive,
 "hidden":a.hidden,"deploySeq":a.seq,"atkCd":a.attack_cooldown(),"respawnAt":a.respawn,"blockedBy":a.blocker.map(|j|j+1),"blocking":ids(&a.held),
 "skill":{"sp":a.sp,"charges":a.charges,"active":a.active,"timeLeft":a.time_left(),"ammoLeft":a.ammo,"opReadyAt":a.op_ready,"nextCastAt":a.next_cast},
 "buffs":a.buffs.iter().map(|b|json!({"key":b.key,"source":b.source.map(|j|j+1),"mods":b.state_mods().as_ref(),"flags":b.flags,"timeLeft":b.left,"shieldCount":b.shield,"shield":b.state_absorption()})).collect::<Vec<_>>(),
 "stats":{"dmg":a.dealt,"taken":a.taken,"heal":a.healed,"kills":a.kills,"attacks":a.attacks},
 "computed":{"maxHp":a.s.hp,"atk":a.s.atk,"def":a.s.def,"res":a.s.res,"aspd":a.s.aspd,"bat":a.s.bat,"blockCnt":a.s.block,"moveSpeed":a.s.speed},
 "route":{"legIdx":a.route.leg,"pts":a.route.path,"ptIdx":a.route.point,"waitLeft":a.route.wait},
 "burn":a.element_gauge("burn"),"swing":a.swinging,"swingTargets":a.swing.targets.iter().map(|(j, _)| j + 1).collect::<Vec<_>>(),"runtime":format!("{a:#?}")
 })).collect::<Vec<_>>();
        json!({"actors":actors,"dp":self.dp,"result":self.result,
 "pending":self.queue.iter().map(|s|json!([s.at,s.input.as_ref()])).collect::<Vec<_>>(),
 "projectiles":self.shots.iter().map(|p|json!({"source":p.source.map(|i|i+1),"target":p.target.map(|j|j+1),"x":p.x,"y":p.y,"speed":p.speed,"age":p.age,"kind":match &p.impact {ShotImpact::Attack{damage,..}=>damage.kind.key(), ShotImpact::Skill{..}=>"skill"}})).collect::<Vec<_>>(),
 "killTempLayers":kill_temp_layers,"timers":self.timers.iter().map(|t|format!("{t:?}")).collect::<Vec<_>>(),"time":self.time(),"rng":self.rng.0})
    }
    // The opening prefix is all allies. Enemy identity and ability are set before insertion.
    // Every later actor must enter here so blocking, healing, and wave ticks can find it.
    fn push_actor(&mut self, mut actor: Actor) {
        let index = self.actors.len();
        if !actor.is_enemy() {
            self.hooks.on_skill_tick.bind(index, &actor);
            self.roster.register(index, &actor);
        } else if let Some(ability) = actor.enemy_ability() {
            actor.wave = (self.registry.waves.schedule)(actor.key(), ability);
            if actor.route.patrol || actor.wave.tick.is_some() || actor.wave.before_tick.is_some() {
                self.wave_tick_actors.push(index);
            }
        }
        if self.boss_pool().is_some() && actor.is_boss() {
            self.boss_actors.push(index);
        }
        if actor.fault.is_some() {
            self.buff_seq.invalid.set(true);
        }
        actor.fields.presence.register_late(index);
        self.frame_order.push(index);
        self.actors.push(actor);
    }

    /// Includes hidden, down and device actors in encounter order, for aura withdrawal.
    #[inline]
    pub fn ally_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.roster.allies.iter().copied()
    }

    // Opening operators occupy a contiguous prefix. Later allies keep their original encounter order.
    fn allies(&self) -> impl Iterator<Item = (usize, &Actor)> {
        self.ally_indices().map(|i| (i, &self.actors[i]))
    }

    /// Deployed operators and summons in encounter order. Death can precede
    /// worklist compaction, so the live bit is authoritative even mid-frame.
    #[inline]
    pub fn deployed_units(&self) -> impl Iterator<Item = (usize, &Actor)> {
        self.acting_allies.iter().copied().filter_map(|i| {
            let a = &self.actors[i];
            a.alive.then_some((i, a))
        })
    }

    fn place_device(&mut self, mut actor: Actor, obstacle: bool) -> usize {
        actor.fields.presence.join(&self.buff_seq, false);
        actor.fields.device = true;
        actor.device_obstacle = obstacle;
        actor.fields.presence.set_alive(true);
        self.seq += 1;
        actor.seq = self.seq;
        actor.aggro = i64::from(self.seq);
        if obstacle {
            self.grid.set_crate(actor.tile(), true);
        }
        let unit = self.actors.len();
        self.push_actor(actor);
        unit
    }

    /// Place an ownerless allied device that does not obstruct movement.
    pub fn spawn_field_device(
        &mut self,
        key: &str,
        name: &str,
        tile: Tile,
        hp: f64,
    ) -> Option<usize> {
        let next = self.actors.len();
        if !self.grid.combat_tile(tile) || self.reserved(tile, Some(next)) {
            return None;
        }
        let hp = if hp.is_finite() && hp > 0. { hp } else { 100. };
        let mut actor = Actor::new(
            key.into(),
            tile,
            Stats {
                hp,
                aspd: 100.,
                bat: 1.,
                taunt: -1.,
                ..Default::default()
            },
        );
        actor.name = json!(name);
        actor.deployed_at = self.time();
        let unit = self.place_device(actor, false);
        self.on_deploy(unit, false);
        self.on_located(unit, false);
        Some(unit)
    }

    /// Whether the enemy still counts as listed: a fallen enemy stays listed for the tick it falls in.
    pub fn in_enemy_list(&self, i: usize) -> bool {
        let a = &self.actors[i];
        a.is_enemy() && (a.alive || a.enemy_list_exit == Some(self.tick))
    }

    fn start(&mut self) {
        for actor in std::mem::take(&mut self.devices) {
            self.place_device(actor, true);
        }
        let order = self
            .field
            .initial_deployment_order(&self.actors[..self.n_ops], self.bottom_up);
        if self.lead_in > 0. {
            // Joint defence deploys pieces every 0.15 s. Other fields space deployments over the opening window.
            let seconds = if self.unite {
                DROP_INTERVAL
            } else {
                let window = self.lead_in - COST_UNLOCK_BEFORE_WAVE - self.dt();
                (window.max(0.) as f32 / (order.len() + 1) as f32).min(DROP_INTERVAL)
            };
            let interval = f64::from(self.frame().wait(seconds)) * self.dt();
            self.prespawn(order.into_iter(), interval);
        } else {
            for i in order {
                self.deploy(i, true);
            }
        }
    }
    fn prespawn(&mut self, mut order: std::vec::IntoIter<usize>, interval: f64) {
        // A failed drop or a carried-down operator consumes no wait.
        while let Some(i) = order.next() {
            if self.deploy(i, true) {
                if !order.as_slice().is_empty() {
                    self.after_effect(interval, true, move |b| b.prespawn(order, interval));
                    return;
                }
            }
        }
        self.finish_opening_after_deploy();
    }
    fn finish_opening_after_deploy(&mut self) {
        self.on_battle_start();
        if !self.unite {
            return;
        }
        if self.lead_in > 0. {
            let wait = self.lead_in + self.dt() - self.time();
            self.after_effect(wait, true, Self::apply_carried_states);
        } else {
            self.apply_carried_states();
        }
    }
    /// Remove fallen units and restore the surviving units’ HP and SP.
    fn apply_carried_states(&mut self) {
        for i in 0..self.n_ops {
            let a = &self.actors[i];
            if a.is_operator() && a.alive && a.carry.down {
                self.force_carried_exit(i);
            }
        }
        self.restore_carried_units();
    }
    fn deploy(&mut self, i: usize, initial: bool) -> bool {
        self.deploy_at(i, initial, None, None, DeployTerms::default())
    }

    fn deploy_at(
        &mut self,
        i: usize,
        initial: bool,
        tile: Option<Tile>,
        rebuild_sp: Option<f64>,
        terms: DeployTerms,
    ) -> bool {
        let a = &self.actors[i];
        if a.alive || a.removing {
            return false;
        }
        let mobile = a.mobile_summon();
        let tile = tile.unwrap_or_else(|| if mobile { a.tile() } else { a.rest_tile() });
        if !self.grid.inside(tile) {
            if terms.dir.is_none() {
                self.actors[i].removed = true;
            }
            return false;
        }
        if !mobile && (!self.grid.combat_tile(tile) || self.reserved(tile, Some(i))) {
            return false;
        }
        if terms.cost.is_some_and(|cost| !self.spend_dp(i, cost, 1e-9)) {
            return false;
        }
        self.draw_summon_card(i, terms.cost.is_some() || terms.force_reduce);
        if !mobile && self.actors[i].can_deploy_over_summon() {
            self.actors[i].removing = true;
            self.clear_deployment_overlap(tile);
            self.actors[i].removing = false;
        }
        let now = self.time();
        let c = self.actors[i].op.clone().unwrap();
        let u = &mut self.actors[i];
        if !mobile {
            u.place(tile.1.into(), tile.0.into());
        }
        if let Some(dir) = terms.dir {
            u.fields.dir.clear();
            u.fields.dir.push_str(dir);
        }
        let first_deploy = u.seq == 0;
        u.clear_fallen_tile();
        u.fields.presence.set_alive(true);
        if i >= self.n_ops
            && let Err(at) = self.frame_order.binary_search(&i)
        {
            self.frame_order.insert(at, i);
        }
        u.acting = true;
        if let Err(at) = self.acting_allies.binary_search(&i) {
            self.acting_allies.insert(at, i);
        }
        u.reset_element_gauges();
        u.clear_deployment_discount();
        u.deployed_at = now;
        u.recalc();
        u.set_full();
        u.cd.wait = Deadline::default();
        u.other_cd = Cooldown::default();
        u.cd_of_combat = false;
        if rebuild_sp.is_some() {
            u.last_attack_at = f64::NEG_INFINITY;
        }
        self.seq += 1;
        u.seq = self.seq;
        u.opening_rank = None;
        u.spend_reborn_card();
        u.aggro = i64::from(self.seq);
        if initial && u.poll_seq.is_none() {
            u.poll_seq = Some(i64::from(self.seq));
        }
        u.sp = 0.;
        u.sp_clock = skills::SpClock::default();
        u.fields.presence.set_active(false);
        u.charges = 0;
        u.duration = CastPhase::default();
        u.ammo = 0;
        u.next_cast = f64::NEG_INFINITY;
        u.poll_block = None;
        u.begin = CastPhase::default();
        u.skill_hold = CastPhase::default();
        u.skill_ready_at = f64::NEG_INFINITY;
        u.spell_pending = false;
        u.attack_mode = u
            .skill_definition()
            .map_or(0, |k| simcore_model::skill_cast_state::default_mode(&k.id));
        u.mode_blocks_attack = simcore_model::skill_cast_state::never_trigger(
            u.character_id().unwrap_or_default(),
            u.attack_mode,
        );
        u.cast_live = false;
        u.last_spell_end = None;
        u.cast_serial = u.cast_serial.wrapping_add(1);
        u.replacing = false;
        u.charged_cast = false;
        u.trigger_ready_tick = 0;
        u.spell_targets.clear();
        u.locked_strike = None;
        u.op_ready = if initial && self.lead_in > 0. {
            self.start_cool // shared seat poll deadline, independent of this piece's landing
        } else if initial {
            now + self.start_cool
        } else {
            f64::NEG_INFINITY
        };
        self.card_cost_deployment_event(i, true);
        self.refresh_range(i);
        self.reset_unit_runtime(i);
        if let Some(k) = &c.skill {
            // Opening hooks see the initial SP; SP carried over from an earlier field is restored later.
            self.gain_skill_points(
                i,
                k.init_sp,
                SpSource::Init,
                SpGainOptions {
                    ignore_lock: true,
                    silent: true,
                },
            );
            let u = &mut self.actors[i];
            if u.sp_cost(k) <= 0. {
                u.charges = if k.kind == SkillKind::Passive {
                    0
                } else {
                    k.charges
                };
            }
            self.open_by_itself(i, k, false);
            // A rebuilt operator starts with its initial SP. The transfer adds a
            // rounded share of the rebuilt skill's total capacity across all charges.
            if let Some(ratio) = rebuild_sp
                && k.kind != SkillKind::Passive
                && !self.actors[i].active
            {
                let max_sp = self.actors[i].sp_cost(k) * k.charges as f64;
                self.gain_skill_points(
                    i,
                    (ratio * max_sp).round_ties_even(),
                    SpSource::Bond,
                    SpGainOptions {
                        ignore_lock: true,
                        silent: true,
                    },
                );
            }
        }
        self.stage_rules.reset(&mut self.actors[i]);
        self.stage_rules.refresh(&mut self.actors[i], now);
        self.actors[i].entered_initially = initial;
        // Without a lead-in the roster starts the fight already standing.
        if !(initial && self.lead_in == 0.) {
            self.begin_entrance(i);
        }
        for t in &c.talents {
            match t {
                Talent::DeployCostDiscount { cut, cap, every } if first_deploy || *every => {
                    self.discount_undeployed_guards(i, *cut, *cap);
                }
                _ => {}
            }
        }
        let deployment_sp = self.owner_deployment_sp(i);
        self.gain_skill_points(i, deployment_sp, SpSource::Init, SpGainOptions::IGNORE_LOCK);
        self.on_deploy(i, initial);
        if self.actors[i].alive && !self.actors[i].is_entering() {
            self.locate(i);
        }
        true
    }

    /// Every way onto the field but the revival in place plays the entrance.
    pub(crate) fn begin_entrance(&mut self, i: usize) {
        let a = &self.actors[i];
        let key = a
            .character_id()
            .filter(|id| !id.is_empty())
            .unwrap_or(a.key());
        // An allied enemy uses its own entrance delay.
        let seconds = if key.starts_with("enemy_") {
            0.
        } else if let Some(seconds) = simcore_model::ally_born::ally_born_time(key) {
            seconds
        } else {
            let reason = format!("no entrance time for {key}");
            self.fault.get_or_insert(reason);
            return;
        };
        // It ends in the first frame that uses the time up. Clip lengths are rounded to a microsecond.
        self.actors[i].entrance = (f64::from(seconds) / self.dt() - 1e-3).ceil().max(0.) as u32;
    }

    /// Counts the entrance down after the unit's own turn, so it acts from the frame after its last one.
    /// Being stunned does not hold it up.
    fn entrance_tick(&mut self, i: usize) {
        let a = &mut self.actors[i];
        if !a.alive || a.entrance == 0 {
            return;
        }
        a.entrance -= 1;
        if a.entrance == 0 {
            a.buff_seq.bump(a.is_enemy());
            self.locate(i);
        }
    }

    /// Skills and talents that wait for the end of the entrance start here.
    pub(crate) fn locate(&mut self, i: usize) {
        let c = self.actors[i].op.clone().unwrap();
        if let Some(k) = &c.skill {
            self.open_by_itself(i, k, true);
        }
        self.on_located(i, self.actors[i].entered_initially);
    }

    /// Opens a skill that needs no trigger, at the one moment it is due: as its owner lands, or once its
    /// entrance is over. An ordinary passive runs from the landing.
    fn open_by_itself(&mut self, i: usize, k: &SkillContent, located: bool) {
        let passive = k.kind == SkillKind::Passive;
        if !passive && !k.activate_on_deploy {
            return;
        }
        match simcore_model::ally_born::appears_on_locate(&k.id) {
            Some(on_locate) if on_locate == located => {
                self.activate(i, k);
            }
            Some(_) => {}
            None if passive => {
                if !located {
                    self.activate(i, k);
                }
            }
            None => {
                let reason = format!("skill {} opens on deployment but has no entrance record", k.id);
                self.fault.get_or_insert(reason);
            }
        }
    }
    fn spawn(&mut self, s: Spawn, position: Option<(f64, f64)>) -> usize {
        let d = s.def;
        let mut a = Actor::new(
            d.key.clone(),
            s.route.start,
            Stats {
                hp: d.max_hp,
                atk: d.atk,
                def: d.def,
                res: d.res,
                aspd: d.aspd,
                bat: d.bat,
                speed: d.move_speed,
                taunt: d.taunt_level,
                regen: d.hp_recovery_per_sec,
                ..Default::default()
            },
        );
        a.fields.presence.join(&self.buff_seq, true);
        a.fields.presence.set_alive(true);
        a.recalc();
        a.set_full();
        a.route = s.route;
        if let Some((x, y)) = position {
            a.place(x, y);
        } else if a.route.spawn_random != (0., 0.) {
            let (dx, dy) = a.route.spawn_random;
            let shift = (dx * (2. * self.rng_draw() - 1.), dy * (2. * self.rng_draw() - 1.));
            a.place(a.x + shift.0, a.y + shift.1);
            a.route.cursor_offset.0 -= shift.0;
            a.route.cursor_offset.1 -= shift.1;
        }
        // The starting point is clamped to the field before the half is assigned.
        // An enemy-side map device stays on its own tile, which can lie on the separator outside the rect.
        a.fixed_device = s.input["fixedDevice"] == true;
        if !a.fixed_device {
            let [r0, r1, c0, c1] = self.enemy_bounds(d.flying);
            a.place(a.x.clamp(c0 - 0.5, c1 + 0.5), a.y.clamp(r0 - 0.5, r1 + 0.5));
        }
        a.route.stable_node = Some(a.route.start);
        a.field_owner = Some(self.field.spawn_owner(&s.input, a.x));
        a.boss = s.input["tag"] == "boss";
        a.input = Some(s.input);

        a.counted = s.counted;
        a.in_total = s.counted && position.is_none();
        a.unite_runtime = self.unite && position.is_some();
        a.children = s.children;
        self.seq += 1;
        a.seq = self.seq;
        a.enemy = Some(Rc::clone(&d));
        a.entered_as = Some(Rc::clone(&d));
        if let Some(pool) = self.boss_pool().filter(|_| a.is_boss()) {
            pool.sync_actor(&mut a);
        }
        self.stage_rules.refresh(&mut a, self.time()); // deploy priority 90 precedes enemy abilities
        if d.born_delay > 0. {
            // While its entrance plays, the enemy neither walks nor attacks. It is blocked, targeted and hit as
            // usual and its cooldowns run.
            let mut born = Buff::new(BORN_STATE, Value::Null);
            born.flags = json!({"noMove":true,"disarm":true});
            born.left = d.born_delay;
            a.put(born);
        }
        let enemy = self.actors.len();
        let spawn = a.position();
        self.push_actor(a);
        self.on_enemy_spawn(enemy, spawn);
        enemy
    }
    /// Stop at the current tick boundary with the first missing runtime field.
    pub fn record_missing_field(&mut self, actor: usize, field: &str) {
        self.fault
            .get_or_insert_with(|| format!("missing {field} for {}", self.actors[actor].key()));
    }

    pub fn fault(&self) -> Option<&str> {
        self.fault.as_deref()
    }
    fn start_battle(&mut self) {
        // Unit kits install before player effects. Deploy hooks can then register their own timers,
        // followed by the battle-start event and the first scheduled phase.
        self.schedule_auras();
        // Devices register after the initial unit kits and before effects installed at battle start.
        if self.stage_rules.enabled() {
            let sustained = Rc::new(std::cell::RefCell::new(Vec::new()));
            let on = Rc::clone(&sustained);
            self.hooks.on_tick.when(None, 0, hooks::Watch::ANYONE, move |battle, now| {
                let mut next = hooks::ON_CHANGE;
                let mut on = on.borrow_mut();
                on.clear();
                for &i in &battle.frame_order {
                    let actor = &mut battle.actors[i];
                    next = next.min(battle.stage_rules.refresh(actor, now));
                    if battle.stage_rules.sustain(actor) {
                        on.push(i);
                    }
                }
                next
            });
            self.hooks.on_tick.when(None, 0, hooks::Watch::ANYONE, move |battle, now| {
                let on = sustained.borrow();
                on.iter().for_each(|&i| {
                    battle.stage_rules.sustain(&mut battle.actors[i]);
                });
                if on.is_empty() { hooks::ON_CHANGE } else { now }
            });
        }
        self.on_effect_setup();
        if self.lead_in > 0. {
            // With an opening, the stage's own enemies are placed before the operators.
            self.spawn_stage_enemies();
        }
        self.start();
        if self.lead_in == 0. {
            self.spawn_stage_enemies();
            self.finish_opening_after_deploy();
        }
    }

    fn commit_target(&mut self, i: usize) {
        self.actors[i].ready = false;
        let a = &self.actors[i];
        let c = a.op.as_ref().expect("deployed unit");
        // The attack can start when the current cast and cooldown both end.
        let due = if a.cooldown_elapsed() {
            a.had_target != Some(false)
        } else {
            a.cast_open.is_some() && a.attack_cooldown() < self.dt() + HALF_FRAME
        };
        if due && !a.flag(Flag::Stun)
            && !a.flag(Flag::Disarm)
            && !self.no_attack(i)
            && !self.heals(i)
            && !c.profile.all_in_range
            && !(a.active && c.skill.as_ref().is_some_and(|k| k.attack.all_in_range))
            && self.unit_can_attack(i)
        {
            self.actors[i].commit = self.targets(i);
        } else {
            self.actors[i].commit.clear();
        }
    }

    fn advance_actor_buffs(&mut self, i: usize, buff_snapshot: &mut Vec<u64>, dt: f64, now: f64) {
        let u = &mut self.actors[i];
        if !u.alive || (u.buffs.is_empty() && u.s.regen <= 0.) {
            return;
        }
        let work = u.attrs.buff_work.unwrap_or_else(|| {
            let enemy = u
                .enemy_ability()
                .is_some_and(self.registry.waves.has_buff_callbacks);
            let work = BuffWork::new(u, enemy, |key| {
                self.stage_has_pulses && self.stage_rules.has_buff_pulse(key)
            });
            u.attrs.buff_work = Some(work);
            work
        });
        let enemy_callbacks = work.enemy_callbacks;
        let first = work.advance_prefix(dt, &mut u.fields.buffs);
        if first == u.buffs.len() && u.s.regen <= 0. {
            return;
        }
        buff_snapshot.clear();
        buff_snapshot.extend(u.buffs[first..].iter().map(|buff| buff.seq));
        for (offset, &seq) in buff_snapshot.iter().enumerate() {
            let u = &self.actors[i];
            if !u.alive {
                break;
            }
            let mut at = first + offset;
            if !u.buffs.get(at).is_some_and(|buff| buff.seq == seq) {
                let Some(index) = u.buffs.iter().position(|buff| buff.seq == seq) else {
                    continue;
                };
                at = index;
            }
            if let Some(amount) = self.actors[i].fields.buffs[at]
                .enemy_bleed
                .as_mut()
                .and_then(|bleed| bleed.pulse(dt))
            {
                self.enemy_bleed_tick(i, amount);
                let Some(index) = self.actors[i].buffs.iter().position(|buff| buff.seq == seq)
                else {
                    continue;
                };
                at = index;
            }
            if self.actors[i].buffs[at].ticker.is_some() {
                let Some(index) = self.run_buff_ticker(i, at, dt) else { continue };
                at = index;
            }
            if self.stage_has_pulses
                && let Some((amount, deepsea)) =
                    self.stage_rules.pulse(&mut self.actors[i], at, dt)
            {
                self.terrain_damage(i, amount, deepsea);
                let Some(index) = self.actors[i].buffs.iter().position(|b| b.seq == seq) else {
                    continue;
                };
                at = index;
            }
            if enemy_callbacks {
                self.tick_enemy_buff(i, seq);
                let Some(index) = self.actors[i].buffs.iter().position(|buff| buff.seq == seq)
                else {
                    continue;
                };
                at = index;
            }
            let u = &mut self.actors[i];
            if !u.buffs[at].left.is_finite() {
                continue;
            }
            let resistible = u.buffs[at].resistible;
            let step = dt / self.status_time_scale(i, resistible);
            let u = &mut self.actors[i];
            u.fields.buffs[at].left = u.buffs[at].after(dt, step);
            if u.buffs[at].left > 1e-9 {
                continue;
            }
            let mut gone = u.fields.buffs.remove(at);
            u.recalc();
            if gone.flags["burstLock"] == true {
                u.reset_element_gauges();
            }
            if let Some(next) = held_take_best(gone.tail.take(), now + 1e-6) {
                u.put(gone.succeeded_by(*next, now));
            }
            if enemy_callbacks {
                self.expire_enemy_buff(i, &gone.key);
            }
            if gone.key == doll::SWITCH || gone.key == doll::SUBSTITUTE {
                self.doll_buff_expired(i, &gone.key);
            }
            if let Some(expire) = gone.on_expire {
                expire(self, i, &gone);
            }
        }
        let u = &self.actors[i];
        if u.alive && u.s.regen > 0. {
            self.recover_hp(i, dt);
        }
    }

    pub fn advance_tick(&mut self) {
        let dt = self.dt();
        if self.result.is_some() || self.fault.is_some() {
            return;
        }
        let now = self.time();
        if self.tick == 0 {
            self.start_battle();
        }
        self.buff_seq.indexed.set(false);
        self.run_timers();
        while self.queue.front().is_some_and(|s| s.at <= now + 1e-9) {
            let s = self.queue.pop_front().unwrap();
            self.spawn(s, None);
        }
        // DP does not rise while the pieces are set down; the lock is released COST_UNLOCK_BEFORE_WAVE
        // before the schedule starts.
        if cost_rises(now, self.lead_in) {
            for slot in 0..self.field.players.len() {
                let next = self
                    .dp_max
                    .min(self.field_dp(slot) + self.dp_recovery(slot) * self.dt());
                *self.field_dp_mut(slot) = next;
            }
        }
        self.acting_allies.retain(|&i| {
            let a = &mut self.actors[i];
            if !a.alive {
                a.commit.clear();
                a.acting = false;
            }
            a.alive
        });
        // A replacement gets its own turn in the next frame.
        // Each pass uses the deployment order at its start. A new deployment invalidates the order.
        let mut order = std::mem::take(&mut self.turn_order);
        if self.turn_seq != self.seq || !self.buff_seq.may_skip() {
            self.turn_seq = self.seq;
            order.clear();
            order.extend(self.frame_order.iter().filter_map(|&i| {
                let a = &self.actors[i];
                a.alive.then(|| (a.birth_order(), i, a.seq))
            }));
            order.sort_unstable();
        }
        let mut buff_snapshot = std::mem::take(&mut self.buff_snapshot);
        let mut publish = true;
        order.retain(|&(_, i, seq)| {
            let here = |b: &Self| b.actors[i].alive && b.actors[i].seq == seq;
            if !here(self) {
                return false;
            }
            let enemy = self.actors[i].is_enemy();
            if !enemy && publish {
                self.build_enemy_index();
                publish = false;
            }
            self.advance_actor_buffs(i, &mut buff_snapshot, dt, now);
            if !here(self) {
                return false;
            }
            if enemy {
                self.buff_seq.indexed.set(false);
                self.enemy_turn(i);
                self.clamp_enemy_position(i);
                publish = true;
            } else {
                if self.actors[i].acting {
                    self.commit_target(i);
                    self.ally_turn(i);
                    if here(self) {
                        self.entrance_tick(i);
                    }
                }
                if here(self) {
                    self.block_turn(i);
                }
            }
            true
        });
        self.buff_snapshot = buff_snapshot;
        self.turn_order = order;
        self.build_enemy_index();
        // Advance skill opening animations after the allies have acted.
        self.begin_pass();
        // Check automatic skills after every unit has updated for this frame.
        self.official_poll_pass();
        self.flights();
        self.displacement_step();
        self.sync_bosses();
        for at in 0..self.roster.strikers.len() {
            let i = self.roster.strikers[at];
            if self.actors[i].alive {
                self.unit_end_tick(i);
            }
        }
        // Keep the owner's event handlers through the frame in which it leaves, and to the end of the next one when it
        // leaves during this pass: its auras let go of their targets there (`hold_aura`).
        let retired = std::mem::take(&mut self.retired_owners);
        self.on_tick(now);
        for owner in retired {
            let actor = &self.actors[owner];
            if !actor.alive && (actor.removed || actor.token.is_some_and(|token| token.removed)) {
                self.remove_actor_handlers(owner);
            } else if !actor.alive && actor.is_enemy() {
                // A fallen enemy never stands up again. What it answers to other than its auras may outlive it.
                self.hooks.remove_auras(owner);
            }
        }
        // Unknown modifiers are flagged at installation. Pick the first actor in
        // encounter order only on the exceptional path, as with a full scan.
        if self.buff_seq.invalid.get()
            && self.fault.is_none()
            && let Some(actor) = self.actors.iter_mut().find(|a| a.fault.is_some())
        {
            self.fault = actor.fault.take();
        }
        if self.fault.is_some() {
            return;
        }
        self.tick += 1;
        let pool_hp = self.boss_pool().map(BossPool::hp);
        if pool_hp == Some(0.)
            || pool_hp.is_none()
                && self.queue.is_empty()
                && !self.timers.iter().any(|t| t.holds_battle())
                && !self.frame_order[self.n_ops..].iter().any(|&i| {
                    let a = &self.actors[i];
                    a.alive && a.enemy.is_some() && !a.fixed_device
                })
        {
            self.finish("cleared");
        } else if self.time() >= self.time_limit - 1e-9 || self.time() >= MAX_BATTLE_SECONDS {
            self.timeout();
        }
    }
    fn timeout(&mut self) {
        for i in self.n_ops..self.actors.len() {
            if self.actors[i].alive
                && self.actors[i].is_enemy()
                && !self.actors[i].is_boss()
                && !self.actors[i].exempt_from_timeout_leak
            {
                self.leak(i, true);
                if self.field.players.len() > 1 {
                    self.record_field_leak(i, true);
                }
            }
        }
        for s in self.queue.drain(..) {
            if s.counted {
                self.total -= 1;
                let slot = self.field.spawn_owner(&s.input, f64::from(s.route.start.1));
                self.field.players[slot].settlement.total -= 1;
            }
            self.unspawned.push(json!({"enemyKey":s.input["enemyKey"],"time":s.at,"tag":s.input["tag"],"sourcePlayerId":s.input["sourcePlayerId"]}));
        }
        self.finish("timeout");
    }

    pub fn force_end(&mut self, reason: &str) {
        if self.result.is_some() {
            return;
        }
        if self.tick == 0 {
            self.start_battle();
        }
        if reason == "timeout" {
            self.timeout();
        } else {
            self.finish("forced");
        }
    }

    pub fn enable_match_events(&mut self) {
        self.match_events = Some(Vec::new());
    }

    pub fn take_match_events(&mut self) -> Vec<Value> {
        self.match_events
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub fn set_match_pool_hp(&mut self, hp: f64) -> Result<(), String> {
        let pool = self
            .final_phase
            .as_mut()
            .and_then(|phase| phase.pool.as_mut())
            .ok_or("field has no shared pool")?;
        if !hp.is_finite() || hp < 0. || hp > pool.max_hp {
            return Err("invalid shared pool HP".into());
        }
        pool.hp = hp;
        Ok(())
    }

    fn match_credit(&self, actor: Option<usize>, seat: Option<usize>, depth: u8) -> Value {
        let owner = seat.map(|slot| &self.field.players[slot].id);
        let Some(i) = actor else { return json!({"ownerId": owner}) };
        let a = &self.actors[i];
        let kind = if a.device {
            "device"
        } else if a.is_operator() {
            "op"
        } else if a.token.is_some() {
            "token"
        } else {
            "other"
        };
        let mut credit = json!({
            "ownerId": owner,
            "uid": a.uid, "kind": kind, "defId": a.key,
            "def": {"tier": a.op.as_ref().map_or(0, |op| op.tier)}
        });
        if let Some(parent) = a.summon_owner().filter(|_| depth < 4) {
            credit["ownerUnit"] = self.match_credit(Some(parent), self.actors[parent].field_owner, depth + 1);
        }
        credit
    }

    /// Life lost to an enemy skill, recorded separately from enemy leaks.
    pub fn lose_boss_life(&mut self, amount: f64) {
        if amount > 0. {
            self.lp_loss += amount;
            if let Some(events) = &mut self.match_events {
                events.push(json!(["lpLoss", amount]));
            }
        }
    }

    fn build_result(&self, reason: Option<&str>) -> Value {
        let mut rosters: Vec<(Vec<Value>, Vec<Value>, u32)> = (0..self.field.players.len())
            .map(|_| (vec![], vec![], 0))
            .collect();
        for (i, a) in self.actors.iter().enumerate() {
            if a.op.is_none() && a.token.is_none() {
                continue;
            }
            let slot = a.field_owner.unwrap_or(0);
            let (stats, end, credited) = &mut rosters[slot];
            let sk = a.op.as_ref().and_then(|c| c.skill.as_ref());
            let sp = sk.map_or(0., |k| a.total_skill_points(k));
            stats.push(json!({"id":i+1,"uid":a.uid,"defId":a.key,"name":a.name,"kind":if a.token.is_some(){"token"}else{"op"},"dmg":a.dealt.round(),"kills":a.kills,"heal":a.healed.round(),"taken":a.taken.round(),"attacks":a.attacks}));
            if a.token.is_none() || !a.uid.is_null() {
                let mut row = json!({"id":i+1,"uid":a.uid,"defId":a.key,"alive":a.alive,"hpPct":if a.alive{(a.hp.get()/a.s.hp).clamp(0.,1.)}else{0.},"sp":(sp*100.).round()/100.,"skillActive":a.active && sk.is_some_and(|k|k.kind!=SkillKind::Passive)});
                if a.is_operator() && !a.alive {
                    row["respawnProgress"] = json!(a.respawn_progress(self.time()));
                }
                end.push(row);
            }
            *credited += a.kills;
        }
        let resolved = self.total.min(self.killed_in_total + self.leaked_in_total);
        let mut per_player = serde_json::Map::new();
        for (slot, (stats, end, credited)) in rosters.into_iter().enumerate() {
            let mut pp = self.field_result(slot);
            pp["unitsEnd"] = Value::Array(end);
            pp["unitStats"] = Value::Array(stats);
            pp["creditedKills"] = json!(credited);
            per_player.insert(self.field.players[slot].id.clone(), pp);
        }
        let mut result = json!({"time":(self.time()*1000.).round()/1000.,"reason":reason,"perPlayer":null,"killed":self.killed,"total":self.total,"resolved":resolved,"errors":0});
        result["perPlayer"] = Value::Object(per_player);
        if !self.unspawned.is_empty() {
            result["unspawned"] = json!(self.unspawned);
        }
        if let Some(pool) = self.boss_pool() {
            result["bossHpLeft"] = json!(pool.hp());
        }
        result
    }

    fn finish(&mut self, reason: &str) {
        let mut result = self.build_result(Some(reason));
        if self.lp_loss > 0. {
            result["lpLoss"] = json!(self.lp_loss);
        }
        self.on_battle_end(&mut result);
        self.shots.clear();
        self.result = Some(result);
    }
}

#[cfg(test)]
mod opening_tests {
    use super::*;

    #[test]
    fn frame_pass_respects_encounter_order_on_redeployment() {
        let mut pass = FramePass::new(2, 9);
        let mut order = vec![0, 1, 4, 7];
        assert_eq!(pass.next(&order), Some(4));
        order.insert(2, 3); // An earlier ally misses this pass.
        order.insert(4, 6); // A later ally still has a turn.
        order.push(9); // New creations wait for the next pass.
        assert_eq!(pass.next(&order), Some(6));
        assert_eq!(pass.next(&order), Some(7));
        assert_eq!(pass.next(&order), None);
    }

    #[test]
    fn the_cost_is_locked_until_half_a_second_before_the_schedule_starts() {
        // The schedule starts at 3.9 s, so DP is locked until 3.4 s.
        assert!(!cost_rises(0., 3.9) && !cost_rises(3.3, 3.9));
        assert!(cost_rises(3.4, 3.9) && cost_rises(3.9, 3.9));
        // Without an opening the cost rises from the first tick.
        assert!(cost_rises(0., 0.));
    }
}

#[cfg(test)]
mod final_phase_tests {
    use super::*;

    #[test]
    fn pool_removes_sub_one_remainders_and_scales_all_leaders() {
        let mut pool = BossPool {
            max_hp: 200.,
            hp: 100.,
            shared: true,
        };
        let mut leader = Actor::default();
        leader.put(Buff::new("hp", json!({"hpPct":0.5})));
        pool.sync_actor(&mut leader);
        assert_eq!(leader.s.hp, 300.);
        assert_eq!(leader.hp.get(), 150.);

        assert_eq!(pool.share(30., leader.s.hp), 30.);
        pool.shared = false;
        assert_eq!(pool.share(30., leader.s.hp), 20.);

        assert_eq!(pool.damage(98.75), 98.75);
        assert_eq!(pool.hp(), 1.25);
        assert_eq!(pool.damage(0.5), 1.25);
        assert_eq!(pool.damage(1.), 0.);
        pool.sync_actor(&mut leader);
        assert_eq!(leader.hp.get(), 0.);
    }

    // an ATTACK_SPEED MULTIPLIER is summed with the others and applied once to (base + additions).
    #[test]
    fn attack_speed_multiplier_scales_base_plus_additions() {
        let mut unit = Actor::default();
        unit.base.aspd = 100.;
        unit.put(Buff::new("plus", json!({"aspd": 60.})));
        unit.put(Buff::new("watch", json!({"aspdPct": -0.25})));
        assert_eq!(unit.s.aspd, 120.);
        unit.put(Buff::new("other", json!({"aspdPct": -0.25})));
        assert_eq!(unit.s.aspd, 80.);
    }
}

#[cfg(test)]
mod max_hp_rescale_tests {
    //! Every change to maximum HP immediately
    //! preserves the current HP fraction.
    use super::*;

    fn unit(max_hp: f64) -> Actor {
        let mut a = Actor::new(
            "u".into(),
            (0, 0),
            Stats {
                hp: max_hp,
                aspd: 100.,
                bat: 1.,
                ..Default::default()
            },
        );
        a.fields.presence.set_alive(true);
        a.recalc();
        a.set_full();
        a
    }

    #[test]
    fn injury_storage_is_lazy_and_clones_do_not_share_live_shields() {
        let mut plain = Buff::new("shield", Value::Null);
        assert_eq!(plain.shield, 0);
        assert!(!plain.injury.scripted_barrier);
        assert!(plain.reactions.is_none());
        plain.shield = 2;
        plain.set_absorption(14.);
        let mut other = plain.clone();
        other.shield -= 1;
        other.set_absorption(5.);
        assert_eq!((plain.shield, plain.absorption()), (2, 14.));
        assert_eq!((other.shield, other.absorption()), (1, 5.));
    }

    #[test]
    fn each_attribute_preserves_its_other_neutral_value() {
        let mut a = unit(100.);
        a.put(Buff::stats(
            "pair",
            [(Attr::AtkFlat, 8.), (Attr::AtkMul, 1.25)],
        ));
        assert_eq!(a.add(Attr::AtkFlat), 8.);
        assert_eq!(a.mul(Attr::AtkMul), 1.25);
        assert_eq!(a.add(Attr::AtkMul).to_bits(), (-0_f64).to_bits());
        assert_eq!(a.mul(Attr::AtkFlat), 1.);
        a.remove("pair");
        assert_eq!(a.add(Attr::AtkFlat).to_bits(), (-0_f64).to_bits());
        assert_eq!(a.mul(Attr::AtkMul), 1.);
    }

    #[test]
    fn unknown_dynamic_modifier_notifies_the_field_even_if_removed_before_tick_end() {
        let mut a = unit(100.);
        let field = Rc::clone(&a.buff_seq);
        a.put(Buff::new("valid", json!({"atkFlat": 8})));
        assert!(!field.invalid.get());
        a.put(Buff::new("unsupported", json!({"unexpectedBoost": 1})));
        a.remove("unsupported");
        assert!(field.invalid.get());
        assert_eq!(a.fault.as_deref(), Some("modifier unexpectedBoost"));

        let mut a = unit(100.);
        a.put(Buff::new("a", Value::Null));
        let mut replacement = Buff::new("a", Value::Null);
        replacement.flags = json!({"unknown": false});
        a.put(replacement);
        assert_eq!(a.fault.as_deref(), Some("flag unknown"));
    }

    #[test]
    fn identical_stats_still_install_the_new_instance_and_reperiod_cooldown() {
        let mut a = unit(100.);
        let mut b = Buff::stats("aura", [(Attr::HpFlat, 20.)]);
        b.left = Frame::FIELD.seconds;
        b.source = Some(1);
        a.put(b);
        a.set_current_hp(60.);
        a.wait_for_attack(1.);
        a.cd.period = 2.;
        let seq = a.buffs[0].seq;
        let mut next = Buff::new("aura", json!({"hpFlat": 20, "shield": 40}));
        next.left = 3.;
        next.source = Some(2);
        a.put(next);
        let installed = &a.buffs[0];
        assert_ne!(installed.seq, seq);
        assert_eq!((installed.left, installed.source), (3., Some(2)));
        assert!(installed.compiled.legacy_shield);
        assert_eq!(installed.absorption(), 40.);
        assert_eq!((a.current_hp(), a.s.hp), (60., 120.));
        assert_eq!((a.attack_cooldown(), a.cd.period), (0.5, 1.));
    }

    #[test]
    fn reapplying_infection_rescales_a_running_attack_interval_like_re_adding_it() {
        // An infection tile renews its effect every frame. The effect arrived while the attack was ready,
        // so the next interval started at the old speed; the renewal moves it to the new speed.
        for renew in [true, false] {
            let mut a = unit(100.);
            a.cd.period = a.attack_period();
            let mut tile = Buff::stats("terrain:infection", [(Attr::Aspd, 20.)]);
            tile.left = 300.;
            a.put(tile);
            assert_eq!(
                (a.cd.period, a.attack_period()),
                (1., 25. * Frame::FIELD.seconds)
            );
            a.wait_for_attack(0.5);
            if renew {
                assert!(a.reapply_terrain("terrain:infection", 300.));
            } else {
                a.put(a.buffs[0].clone());
            }
            assert!(
                (a.attack_cooldown() - 12.5 * Frame::FIELD.seconds).abs() < 1e-12,
                "{}",
                a.attack_cooldown()
            );
            assert_eq!(a.cd.period, 25. * Frame::FIELD.seconds);
        }
    }

    #[test]
    fn renewing_periodic_damage_keeps_the_attack_timer_from_the_cast() {
        let mut a = unit(100.);
        let mut poison = Buff::new("poison", Value::Null);
        poison.left = Frame::FIELD.seconds;
        a.put_or_extend(poison.clone());
        a.cd.period = a.attack_period();
        a.put(Buff::stats("speed", [(Attr::Aspd, 20.)]));
        a.wait_for_attack(0.5);
        poison.left = 3.;
        a.put_or_extend(poison);
        assert_eq!(a.buffs[0].left, 3.);
        assert_eq!((a.attack_cooldown(), a.cd.period), (0.5, 1.));
    }

    #[test]
    fn extending_the_same_winning_modifier_keeps_the_current_attack_interval() {
        let mut a = unit(100.);
        a.cd.period = a.attack_period();
        let mut buff = Buff::stats("slowdown", [(Attr::AspdPct, -0.2)]);
        buff.source = Some(1);
        buff.value = Some(0.2);
        buff.left = Frame::FIELD.seconds;
        a.put(buff);
        a.wait_for_attack(0.5);
        assert_ne!(a.attack_period(), a.cd.period);
        assert!(a.refresh_duration("slowdown", 3.));
        assert_eq!(a.buffs[0].left, 3.);
        assert_eq!((a.attack_cooldown(), a.cd.period), (0.5, 1.));
        assert!(a.refresh_duration("slowdown", f64::INFINITY));
        assert_eq!((a.attack_cooldown(), a.cd.period), (0.5, 1.));
    }

    #[test]
    fn renewing_a_timed_range_extension_for_good_makes_it_permanent_at_once() {
        let mut a = unit(100.);
        let mut b = Buff::stats("range", [(Attr::RangeExtend, 1.)]);
        b.persist = true;
        b.left = 3.;
        a.put(b);
        assert_eq!(a.attrs.permanent_range, 0.);
        a.range_dirty = false;
        assert!(a.refresh_duration("range", 5.));
        assert!(a.attrs.timed && !a.range_dirty);
        assert!(a.refresh_duration("range", f64::INFINITY));
        assert_eq!(a.attrs.permanent_range, 1.);
        assert!(!a.attrs.timed && a.range_dirty);
    }

    #[test]
    fn replacements_rebuild_when_a_layer_or_its_timer_class_changes() {
        let mut a = Actor::default();
        let mut b = Buff::stats("range", [(Attr::RangeExtend, 1.)]);
        b.persist = true;
        a.put(b);
        assert_eq!(a.attrs.permanent_range, 1.);
        let mut b = a.buffs[0].clone();
        b.left = Frame::FIELD.seconds;
        a.put(b);
        assert_eq!(a.attrs.permanent_range, 0.);
        assert!(a.attrs.timed);
        let mut b = a.buffs[0].clone();
        b.stacks = 2;
        a.put(b);
        assert_eq!(a.add(Attr::RangeExtend), 2.);
        let mut b = a.buffs[0].clone();
        b.left = f64::INFINITY;
        a.put(b);
        assert_eq!(a.attrs.permanent_range, 2.);
        assert!(!a.attrs.timed);
        for n in [1, 2] {
            a.put(Buff::new(
                "many",
                json!({"atkFlat":1, "defFlat":1, "hpFlat":n}),
            ));
            assert_eq!(a.add(Attr::HpFlat), f64::from(n));
        }
        // Lifecycle transitions can retire one effect before replacing another.
        a.fields.buffs.remove(1);
        a.put(a.buffs[0].clone());
        assert_eq!(a.add(Attr::HpFlat), 0.);
        for x in [-0.0_f64, 0.] {
            a.put(Buff::stats("delta", [(Attr::AtkFlat, x)]));
            assert_eq!(a.add(Attr::AtkFlat).to_bits(), x.to_bits());
        }
    }

    #[test]
    fn hp_sync_rescales_at_once_on_add_change_and_removal() {
        let mut a = unit(1000.);
        a.set_current_hp(500.);
        a.put(Buff::new("up", json!({"hpPct": 0.5})));
        // 50 % of 1500
        assert_eq!(a.current_hp(), 750.);
        a.put(Buff::new("up", json!({"hpPct": 1.0}))); // same key, new value: 2000
        assert_eq!(a.current_hp(), 1000.);
        a.remove("up");
        assert_eq!(a.current_hp(), 500.);
        a.put(Buff::new("down", json!({"hpMul": 0.5})));
        assert_eq!(a.current_hp(), 250.);
    }

    #[test]
    fn hp_sync_full_unit_stays_full_through_a_change() {
        let mut a = unit(1000.);
        a.put(Buff::new("up", json!({"hpFlat": 234.5})));
        assert_eq!(a.current_hp(), a.max_hp());
        assert!(a.current_hp() >= a.max_hp() - 1e-9); // a full-HP check made right after the change
        a.remove("up");
        assert_eq!(a.current_hp(), 1000.);
    }

    #[test]
    fn hp_sync_two_changes_in_one_frame_compose_to_the_final_ratio() {
        let mut a = unit(1000.);
        a.set_current_hp(400.);
        a.put(Buff::new("x", json!({"hpPct": 0.5})));
        a.put(Buff::new("y", json!({"hpPct": 0.5})));
        assert!((a.current_hp() - 800.).abs() < 1e-9);
        assert!((a.hp_ratio() - 0.4).abs() < 1e-12);
    }

    #[test]
    fn hp_sync_divides_before_multiplying() {
        // Preserve the fraction of HP remaining when maximum HP changes.
        let mut a = unit(3.);
        a.set_current_hp(1.);
        a.put(Buff::new("x", json!({"hpFlat": 4.})));
        assert_eq!(a.current_hp(), 1. / 3. * 7.);
    }

    #[test]
    fn hp_sync_leaves_a_unit_that_is_not_alive() {
        let mut a = unit(1000.);
        a.set_current_hp(500.);
        a.fields.presence.set_alive(false);
        a.put(Buff::new("x", json!({"hpPct": 1.0})));
        assert_eq!(a.current_hp(), 500.);
    }
}

#[cfg(test)]
mod attribute_layer_tests {
    //! Calculate flat, percentage, final flat and
    //! final multiplicative bonuses in that order.
    use super::*;

    #[test]
    fn buff_clock_stops_before_any_effect_that_can_change_the_snapshot() {
        let mut a = Actor::new("u".into(), (0, 0), Stats::default());
        a.put(Buff::new("passive", Value::Null));
        let mut buff = Buff::new("duration", Value::Null);
        buff.left = 2. * Frame::FIELD.seconds;
        a.put(buff);
        a.put(Buff::new("terrain", Value::Null));
        let work = BuffWork::new(&a, false, |key| key == "terrain");
        assert_eq!(work.first, 1);
        assert_eq!(
            work.advance_prefix(Frame::FIELD.seconds, &mut a.fields.buffs),
            2
        );
        assert_eq!(a.buffs[1].left, Frame::FIELD.seconds);
        // The expiring effect still needs its original expiry handler, exactly once.
        assert_eq!(
            work.advance_prefix(Frame::FIELD.seconds, &mut a.fields.buffs),
            1
        );
        assert_eq!(a.buffs[1].left, Frame::FIELD.seconds);
        a.attrs.buff_work = Some(work);
        a.refresh_duration("duration", 4.);
        a.fields.buffs[1].ticker = Some(Cadence::delayed(1.).ticker(0., |_, _, _| {}));
        assert_eq!(
            work.advance_prefix(Frame::FIELD.seconds, &mut a.fields.buffs),
            1
        );
        assert_eq!(a.buffs[1].left, 4.);
        a.remove("duration");
        assert!(a.attrs.buff_work.is_none());
        assert_eq!(BuffWork::new(&a, false, |key| key == "terrain").first, 1);
        assert_eq!(BuffWork::new(&a, true, |_| false).first, 0);
    }

    #[test]
    fn attack_modifiers_follow_replacement_and_removal() {
        let mut a = Actor::new("u".into(), (0, 0), Stats::default());
        let mut b = Buff::new("slowdown", Value::Null);
        b.value = Some(1.);
        a.put(b);
        assert_eq!(a.slow_down(), 0.03);
        let mut b = Buff::new("slowdown", Value::Null);
        b.value = Some(0.25);
        a.put(b);
        a.put(Buff::new("palsy", Value::Null));
        assert!(a.attrs.has_palsy);
        assert_eq!(a.slow_down(), 0.75);
        a.remove("slowdown");
        a.remove("palsy");
        assert_eq!(a.slow_down(), 1.);
        assert!(!a.attrs.has_palsy);
    }

    #[test]
    fn numeric_effects_stay_inline_until_observed_and_keep_their_clock() {
        let mut a = Actor::new("u".into(), (0, 0), Stats::default());
        let mut b = Buff::stats("tile", [(Attr::AtkPct, 0.25), (Attr::Aspd, 20.)]);
        b.left = 3.;
        a.put(b);
        let seq = a.buffs[0].seq;
        assert!(a.attrs.timed);
        assert!(a.refresh_duration("tile", 8.));
        assert!(a.refresh_duration("tile", 2.));
        assert_eq!((a.buffs[0].seq, a.buffs[0].left), (seq, 8.));
        assert!(a.buffs[0].mods.get().is_none());
        assert_eq!(a.add(Attr::Aspd), 20.);
        assert_eq!(*a.buffs[0].mods(), json!({"atkPct": 0.25, "aspd": 20.}));
        a.put(Buff::stats("tile", [(Attr::DmgTakenMul, 0.75)]));
        assert_eq!(a.add(Attr::Aspd), 0.);
        assert_eq!(a.mul(Attr::DmgTakenMul), 0.75);
        assert!(a.buffs[0].compiled.injury_mod);
        assert!(!a.attrs.timed);
    }

    #[test]
    fn injury_modifiers_survive_replacement_with_unchanged_stats() {
        let mut a = Actor::new("u".into(), (0, 0), Stats::default());
        let scalar = Buff::stats("armor", [(Attr::PhysTakenMul, 0.6)]);
        a.put(scalar.clone());
        let mut shield = scalar;
        shield.set_absorption(100.);
        a.put(shield);
        assert_eq!(a.buffs[0].absorption(), 100.);
        assert_eq!(attributes::Compiled::stat(&a.buffs[0], Attr::PhysTakenMul), Some(0.6));
        assert!(a.buffs[0].mods.get().is_none());
        a.remove("armor");
        a.put(Buff::new("roll", json!({"atkFlat":1,"defFlat":2,"dodgeArts":0.25})));
        assert_eq!(attributes::Compiled::stat(&a.buffs[0], Attr::DodgeArts), Some(0.25));
    }

    #[test]
    fn replacing_a_cloned_buff_recompiles_stats_flags_and_injury_filters() {
        let mut a = Actor::new("u".into(), (0, 0), Stats::default());
        let mut buff = Buff::new("x", json!({"spCostFlat": 1.5, "dmgTakenMul": 0.5}));
        buff.flags = json!({"stun":true});
        buff.stacks = 2;
        a.put(buff);
        assert_eq!(a.skill_cost_flat, 3.);
        assert!(a.flag(Flag::Stun) && a.buffs[0].compiled.injury_mod);
        let mut next = a.buffs[0].clone();
        next.mods = json!({"atkFlat":5,"aspd":2,"hpFlat":10,"shield":4}).into();
        next.flags = json!({"stun":false,"freeze":true});
        a.put(next);
        assert_eq!(a.buffs.len(), 1);
        assert_eq!(a.skill_cost_flat, 0.);
        assert_eq!(a.add(Attr::AtkFlat), 10.);
        assert_eq!(a.add(Attr::HpFlat), 20.);
        assert!(!a.flag(Flag::Stun) && a.flag(Flag::Freeze));
        assert!(!a.buffs[0].compiled.injury_mod && a.buffs[0].compiled.legacy_shield);
        a.remove("x");
        assert!(!a.flag(Flag::Freeze));
    }

    #[test]
    fn attribute_layers_all_attributes_compose_the_same_way() {
        let base = Stats {
            hp: 1000.,
            atk: 500.,
            def: 200.,
            res: 10.,
            aspd: 100.,
            bat: 1.6,
            block: 2.,
            speed: 1.,
            sp_rate: 1.,
            ..Default::default()
        };
        let mut a = Actor::new("u".into(), (0, 0), base);
        a.fields.presence.set_alive(true);
        a.put(Buff::new(
            "all",
            json!({
                "hpFlat":100,"hpPct":0.5,"hpFinal":50,"hpMul":2,
                "atkFlat":100,"atkPct":0.5,"atkFinal":10,"atkMul":2,
                "defFinal":30,
                "resPct":0.5,"resFinal":5,"resMul":0.5,
                "aspd":20,"aspdPct":0.1,"aspdFinal":5,"aspdMul":1.5,
                "batFlat":0.4,"batPct":-0.5,"batFinal":0.2,"batMul":0.8,
                "blockCnt":1,"blockPct":-0.5,"blockFinal":0,"blockMul":1,
                "movePct":1,"moveFinal":0.5,"moveMul":0.5,
                "massPct":1,"massFinal":1,"massMul":2,
                "spRecoveryPct":0.5,"spRecoveryFinal":0.5
            }),
        ));
        assert!(a.fault.is_none(), "{:?}", a.fault);
        assert_eq!(a.s.hp, 3400.); // ((1000 + 100) × 1.5 + 50) × 2
        assert_eq!(a.s.atk, 1820.); // ((500 + 100) × 1.5 + 10) × 2
        assert_eq!(a.s.def, 230.); // 200 + 30 (final addition)
        assert_eq!(a.s.res, 10.); // (10 × 1.5 + 5) × 0.5
        assert_eq!(a.s.aspd, 205.5); // ((100 + 20) × 1.1 + 5) × 1.5
        assert!((a.s.bat - 0.96).abs() < 1e-12); // ((1.6 + 0.4) × 0.5 + 0.2) × 0.8
        assert_eq!(a.s.block, 2.); // (2 + 1) × 0.5 = 1.5, ties to even
        assert_eq!(a.s.speed, 1.25); // (1 × 2 + 0.5) × 0.5
        assert_eq!(a.s.sp_rate, 2.); // 1 × 1.5 + 0.5
        assert_eq!(a.mass(), 2.); // ((0 + 0) × 2 + 1) × 2
    }

    #[test]
    fn cultivation_rounds_a_float_product_to_even() {
        for (base, factor, panel) in [
            (258., 1.05, 271.),
            (670., 1.05, 703.),
            (1050., 1.05, 1102.),
            (1070., 1.05, 1124.),
            (515., 1.1, 566.),
            (515., 1., 515.),
        ] {
            assert_eq!(cultivated(base, factor), panel, "{base} x {factor}");
        }
    }

    /// Clamp both the raw and the modified attribute.
    /// Bonuses therefore start at the clamped
    /// base even for raw values below the minimum.
    #[test]
    fn ranges_raw_value_is_clamped_before_the_additions_and_the_result_after() {
        let base = Stats {
            hp: 1000.,
            aspd: 0.,
            bat: 4.5,
            speed: 1.,
            taunt: 0.,
            ..Default::default()
        };
        let mut a = Actor::new("u".into(), (0, 0), base);
        a.fields.presence.set_alive(true);
        a.put(Buff::new(
            "x",
            json!({"aspd": 80, "taunt": 5, "moveMul": 0.01}),
        ));
        assert_eq!(a.s.aspd, 100.); // raw 0 → 20, then + 80
        assert_eq!(a.interval(), 4.5);
        assert_eq!(a.s.taunt, 2.); // Taunt level stays within -2..2.
        assert_eq!(a.s.speed, 0.1); // MOVE_SPEED ≥ 0.1
        a.put(Buff::new("y", json!({"aspd": 900})));
        assert_eq!(a.s.aspd, 1000.); // the attribute has no maximum ...
        assert_eq!(a.interval(), 4.5 * 100. / 600.); // ... the interval formula caps it at 600
        a.put(Buff::new("z", json!({"massFlat": -1})));
        assert_eq!(a.mass(), -1.); // MASS_LEVEL unbounded
    }

    #[test]
    fn attribute_layers_multiplier_sum_floors_at_zero_and_final_scalers_multiply() {
        let mut a = Actor::new(
            "u".into(),
            (0, 0),
            Stats {
                def: 100.,
                aspd: 100.,
                bat: 1.,
                ..Default::default()
            },
        );
        a.fields.presence.set_alive(true);
        a.put(Buff::new("x", json!({"defPct": -0.8, "defFinal": 40})));
        a.put(Buff::new("y", json!({"defPct": -0.8, "defMul": 0.5})));
        a.put(Buff::new("z", json!({"defMul": 0.5})));
        // (100 × max(0, 1 − 1.6) + 40) × 0.5 × 0.5
        assert_eq!(a.s.def, 10.);
    }
}

#[cfg(test)]
mod cooldown_frames {
    use super::*;

    #[test]
    fn both_attacks_check_before_advancing_and_share_pauses() {
        for frame in [Frame::FIELD, Frame::LEADER] {
            let mut a = Actor::default();
            a.buff_seq.frame.set(frame);
            let mut left = [0.432, 0.7];
            a.wait_for_attack(left[0]);
            a.other_cd.wait = Deadline::after(0, a.dt(), left[1], TIMER_EPS);
            for n in 0..80 {
                if n == 7 || n == 20 {
                    std::mem::swap(&mut a.cd, &mut a.other_cd);
                    left.swap(0, 1);
                }
                if n == 17 {
                    a.set_kit_cooldown(0.095);
                    left[0] = 0.095;
                }
                let run = !(9..13).contains(&n);
                let before = (left[0] <= 0., left[1] <= 0.);
                assert_eq!(a.advance_attacks(run), before);
                if run {
                    for t in &mut left {
                        *t -= frame.seconds;
                        if *t <= TIMER_EPS {
                            *t = 0.;
                        }
                    }
                }
                assert!((a.attack_cooldown() - left[0]).abs() < 1e-9);
                assert!((a.other_cd.wait.left(a.attack_turn, a.dt()) - left[1]).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn half_frames_round_up_without_promoting_values_below_the_tie() {
        let mut a = Actor::default();
        a.fields.presence.set_alive(true);
        a.base.aspd = 120.;
        a.replace_base_attack_interval(2.3);
        assert_eq!(a.attack_period(), 58. * Frame::FIELD.seconds);
        a.replace_base_attack_interval(2.299999);
        assert_eq!(a.attack_period(), 57. * Frame::FIELD.seconds);
    }

    #[test]
    fn speed_change_preserves_the_exact_elapsed_fraction() {
        let mut a = Actor::default();
        a.fields.presence.set_alive(true);
        a.base.bat = 1.;
        a.base.aspd = 100.;
        a.recalc();
        a.cd.period = a.interval();
        a.wait_for_attack(a.cd.period * 0.5);
        a.replace_base_attack_interval(0.915);
        assert!((a.attack_cooldown() - 0.915 / 2.).abs() < 1e-9);
        a.recalc();
        assert!((a.attack_cooldown() - 0.915 / 2.).abs() < 1e-9);
    }
}
