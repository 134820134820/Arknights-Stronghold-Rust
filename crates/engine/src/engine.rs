mod attack;
mod attacks;
pub use attacks::{ReturnProgress, ReturningAttack};
mod attract;
mod displacement;
mod doll;
mod fear;
pub use attack::heal::HealOptions;
pub use attack::helpers::{
    AttackType, CANCELLED, Calculation, DAMAGE_WITHOUT_MODIFY, DamageCancellation, DamageEvent,
    StatusEvent,
};
pub mod hooks;
mod pursuit;
pub use displacement::PushDirection;
pub use simcore_model::combat::DeathReason;
mod lifecycle;
pub(crate) mod map_units;
mod movement;
mod skills;
pub use skills::{SkillActivation, SpGainOptions, SpSource};
pub mod stage;
mod targeting;
pub use targeting::{EnemyTiles, RadiusOrder, TileCoverage};
mod team_field;
use crate::spec_check::{BattleInput, BattleKind};
use crate::trace::{self, Field, Finite, Output, Seq};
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
    battle_spec::{CarryState, DeviceOwners, resolved_unit_bonds},
    state::ContentState,
};
use stage::StageRules;
use std::collections::VecDeque;
use std::rc::Rc;
use std::{any::Any, cell::Cell};
use team_field::TeamField;
#[path = "timers.rs"]
mod timers;
#[path = "unit_runtime.rs"]
mod unit_runtime;
pub use unit_runtime::{SkillCostRounding, UnitImpact};
#[path = "wave_runtime.rs"]
pub(crate) mod wave_runtime;
use timers::{Action, Timer};
#[path = "area.rs"]
mod area;
/// How a direct attack applies damage, independent of the projectile animation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AttackPath {
    #[default]
    Melee,
    Ranged,
}
pub use movement::EnemyRelocation;
pub use wave_runtime::{
    CompanionDeath, EnemyAttackProfile, EnemyShotTarget, StaticEnemy, WaveChildSpawn, WaveRegistry,
    WaveTimer,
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
const DEFAULT_PROJECTILE_AGE: f64 = 10.;
pub const DT: f64 = 1. / 30.;
const AUTO_CAST_POLL_TICKS: u32 = 6;
const AUTO_CAST_BLOCK_POLLS: u32 = 10;
const AUTO_OP_COOLDOWN: f64 = 3.;
use simcore_model::json::{list, num, tile};
fn mods(v: &Mods) -> Value {
    Value::Object(v.iter().map(|(k, n)| (k.clone(), json!(n))).collect())
}
fn countdown(cd: f64) -> f64 {
    if cd - DT > 1e-9 { cd - DT } else { 0. }
}
fn ids(v: &[usize]) -> Vec<usize> {
    v.iter().map(|i| i + 1).collect()
}
/// Optional ordering and absorption limits for a buff in injuryEffects.
#[derive(Clone, Copy, Debug, Default)]
pub struct BuffInjury {
    pub priority: i32,
    pub shield_types: Option<&'static [DamageType]>,
    pub keep_empty_shield: bool,
    /// Private injury absorption: subtract without a block and remove after the hit settles.
    pub scripted_barrier: bool,
    pub fixed_reduction: Option<FixedDamageReduction>,
    pub physical_block_probability: f64,
    pub block_probability: f64,
    pub conditional_shield: Option<ConditionalShield>,
    /// Modify this buff's incoming amount before its shield consumes the hit.
    pub adjust: Option<fn(&Actor, &DamageEvent, &mut f64)>,
    pub dodge: Option<InjuryDodge>,
    pub reaction: Option<InjuryReaction>,
    /// Observe the remainder of this hit at this buff's position, including cancellations.
    pub observe: Option<InjuryObserver>,
}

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

#[derive(Clone, Copy, Debug)]
pub struct ConditionalShield {
    pub layers: u32,
    pub matches: fn(&Battle, usize, &DamageEvent) -> bool,
}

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
    pub apply: fn(&mut Battle, usize, &DamageEvent, &mut f64) -> Option<InjurySettled>,
}

#[derive(Clone, Debug)]
pub struct Buff {
    pub seq: u64,
    pub key: String,
    abnormal: bool,
    pub(super) catalogue_status: bool,
    /// Whether resistance shortens this status's duration.
    pub(super) resistible: bool,
    status_alias: Option<&'static str>,
    fear: Option<fear::Stamp>,
    pub source: Option<usize>,
    pub left: f64,
    mods: Value,
    pub flags: Value,
    pub persist: bool,
    /// Keep current HP when this buff changes max HP, clamped to the new maximum.
    pub keep_current_hp: bool,
    /// Pause route movement during windup, while route waits still advance.
    pub hold_route_movement: bool,
    /// Delay after release for this individual source of stealth.
    pub stealth_restore: f64,
    enemy_bleed: Option<EnemyBleed>,
    pub ticker: Option<BuffTicker>,
    pub on_expire: Option<hooks::BuffOnRemove>,
    pub shield: i32,
    absorption: f64,
    pub injury: BuffInjury,
    /// Runs inside injury when the last hit shield or barrier is consumed.
    pub on_injury_remove: Option<hooks::BuffOnRemove>,
    pub stacks: usize,
    /// Independently timed same-key instances, capped by this count. None replaces by key.
    pub independent_limit: Option<usize>,
    // Strength of a strongest-wins effect and the weaker grants waiting behind it.
    value: Option<f64>,
    tail: Option<Box<Held>>,
}
#[derive(Clone, Copy, Debug)]
pub struct BuffTicker {
    pub interval: f64,
    pub acc: f64,
    pub data: f64,
    pub tick: fn(&mut Battle, usize, &Buff),
}
#[derive(Clone, Copy, Debug)]
struct EnemyBleed {
    amount: f64,
    elapsed: f64,
}
impl EnemyBleed {
    fn pulse(&mut self) -> Option<f64> {
        self.elapsed += DT;
        if self.elapsed < 1. - 1e-9 {
            return None;
        }
        self.elapsed -= 1.;
        Some(self.amount)
    }
}
#[derive(Clone, Debug)]
struct Held {
    value: f64,
    until: f64,
    mods: Value,
    /// Who granted this waiting entry (withdraw_strongest; the entry's source once it is promoted).
    source: Option<usize>,
    tail: Option<Box<Held>>,
}
// The waiting grants of a strongest-wins effect: every grant that does not hold it now, each with its own end
// (a grant that would end before the holder must stay, so withdrawing the holder early can fall back on it).
// Order does not matter; the next holder is picked by held_take_best.
/// Add a waiting grant at `now`: the ended ones go, and so does the earlier grant of the same source (a source's new grant
/// replaces its old one — 同源刷新); a source-less grant replaces an equal one that ends no later.
fn held_push(tail: Option<Box<Held>>, mut incoming: Box<Held>, now: f64) -> Option<Box<Held>> {
    let mut kept = None;
    let mut next = tail;
    while let Some(mut held) = next {
        next = held.tail.take();
        let replaced = match (held.source, incoming.source) {
            (Some(a), Some(b)) => a == b,
            (None, None) => {
                (held.value - incoming.value).abs() <= 1e-12 && held.until <= incoming.until
            }
            _ => false,
        };
        if held.until > now && !replaced {
            held.tail = kept;
            kept = Some(held);
        }
    }
    incoming.tail = kept;
    Some(incoming)
}
/// The strongest grant still running at `now` (ties: the later end, then the earlier in the list) and the other running
/// grants as its waiting list. With no withdrawal this is the grant the old "outlives the holder" queue promoted.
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
        let (b, d) = (&live[best], h.value.abs() - live[best].value.abs());
        if d > 1e-12 || (d.abs() <= 1e-12 && h.until > b.until + 1e-12) {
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
// Modifier and flag names the core gives their reference meaning. A buff carrying any other name
// latches a fault and the battle bails out at the end of the tick.
const BUFF_LOCAL_MODS: &[&str] = &["buffDamageMul", "statusResistance", "shield"];

mod attributes;
pub use attributes::{Attr, Flag};
use attributes::{Attributes, FLAG_KEYS, MOD_KEYS};
impl Buff {
    fn unknown_name(&self) -> Option<String> {
        let unknown_mod = self.mods.as_object().and_then(|mods| {
            mods.keys().find(|key| {
                !MOD_KEYS.contains(&key.as_str()) && !BUFF_LOCAL_MODS.contains(&key.as_str())
            })
        });
        unknown_mod
            .map(|key| format!("modifier {key}"))
            .or_else(|| {
                self.flags.as_object().and_then(|flags| {
                    flags
                        .keys()
                        .find(|key| !FLAG_KEYS.contains(&key.as_str()))
                        .map(|key| format!("flag {key}"))
                })
            })
    }

    fn reference_mods(&self) -> std::borrow::Cow<'_, Value> {
        use std::borrow::Cow;
        let Some(mods) = self.mods.as_object() else {
            return Cow::Borrowed(&self.mods);
        };
        if !BUFF_LOCAL_MODS.iter().any(|key| mods.contains_key(*key)) {
            return Cow::Borrowed(&self.mods);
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

    pub fn absorption(&self) -> f64 {
        self.mods["shield"].as_f64().unwrap_or(self.absorption)
    }

    /// HP shield on a detached buff descriptor, independent of visible Attribute mods.
    pub fn set_absorption(&mut self, hp: f64) {
        if let Some(legacy) = self.mods.get_mut("shield") {
            *legacy = json!(hp);
        } else {
            self.absorption = hp;
        }
    }
    pub fn mods(&self) -> &Value {
        &self.mods
    }
    /// A buff descriptor with a JS `status` tag, such as weightless.
    pub fn new_status(key: &str, mods: Value) -> Self {
        let mut buff = Self::new(key, mods);
        buff.catalogue_status = true;
        buff
    }

    /// A content buff whose JS `status` differs from its key (缇缇's `titi:ward` with `status: 'sleep'`): status
    /// queries (`has_catalogue_status`, the `entered` flag of a status application) read `status`, removal reads the key.
    pub fn new_status_as(key: &str, status: &'static str, mods: Value) -> Self {
        let mut buff = Self::new_status(key, mods);
        buff.status_alias = Some(status);
        buff
    }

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
            fear: None,
            source: None,
            left: f64::INFINITY,
            mods,
            flags: Value::Null,
            persist: false,
            keep_current_hp: false,
            hold_route_movement: false,
            stealth_restore: 3.,
            enemy_bleed: None,
            ticker: None,
            on_expire: None,
            shield: 0,
            absorption: 0.,
            injury: BuffInjury::default(),
            on_injury_remove: None,
            stacks: 1,
            independent_limit: None,
            value: None,
            tail: None,
        }
    }
    fn reference_absorption(&self) -> f64 {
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
    Move(Tile, bool),
    Wait(f64),
    Hide,
    Appear(Tile),
}
const MAX_BATTLE_SECONDS: f64 = 3600.;
/// Cost generation unlocks this many battle seconds before the wave schedule starts.
const COST_UNLOCK_BEFORE_WAVE: f64 = 0.5;
/// Whether the deployment cost rises at fight second `now` of a fight whose schedule starts at `lead_in`.
fn cost_rises(now: f64, lead_in: f64) -> bool {
    now >= lead_in - COST_UNLOCK_BEFORE_WAVE - 1e-9
}
/// The buff key that holds an enemy in its entrance delay state (`EnemyDef::born_delay`).
pub const BORN_STATE: &str = "born";

#[derive(Clone, Debug, Default)]
struct Route {
    legs: Vec<Leg>,
    leg: usize,
    path: Vec<Tile>,
    point: usize,
    version: u32,
    wait: Option<f64>,
    start: Tile,
    patrol: bool,
    stationary_end: Option<(f64, f64)>,
}
#[derive(Debug, Default)]
pub struct Actor {
    fields: ActorFields,
    buff_seq: Rc<Cell<u64>>,
    boomerangs_out: (u32, usize),
    token: Option<Token>,
    field_owner: Option<usize>,
    carry: CarryState,
    enemy_carrier: Option<usize>,
    move_speed_floor: f64,
    unite_runtime: bool,
    key: String,
    name: Value,
    uid: Value,
    op: Option<Rc<UnitContent>>,
    enemy: Option<Rc<EnemyDef>>,
    device_obstacle: bool,
    input: Value,
    hp: Cell<f64>,
    base: Stats,
    defer_deploy: bool,
    removing: bool,
    removed: bool,
    pursuit: Option<pursuit::Pursuit>,
    home: Tile,
    first_granted_bond: Option<usize>,
    seq: u32,
    aggro: i64,
    cd: f64,
    held: Vec<usize>,
    commit: Vec<usize>,
    swinging: bool,
    swing: Vec<usize>,
    strike_tick: u32,
    /// An operator's wind-up under way (model 2); the wind-up itself is in Battle::windups (kept out of every actor).
    windup_on: bool,
    /// The attack interval the cooldown was set to at the last model-2 cast (0: none), for reperiod_cooldown.
    cd_period: f64,
    /// The current deployment still has an unfinished attack with an attack-end event pending.
    pub(crate) cast_open: Option<u32>,
    pub(crate) attack_streak: Option<u32>,
    attack_state_until: f64,
    had_target: Option<bool>,
    attrs: Attributes,
    sp: f64,
    skill_cost_multiplier: Option<f64>,
    skill_cost_rounding: SkillCostRounding,
    skill_cost_flat: f64,
    charges: usize,
    skill_casts: u32,
    op_ready: f64,
    poll_block: Option<u32>,
    poll_seq: Option<i64>,
    casting: bool,
    begin_left: f64,
    /// The tick the begin animation was entered on: it first runs down on the next one.
    begin_tick: u32,
    cast_end: Option<bool>,
    cast_refund: usize,
    ammo: usize,
    next_cast: f64,
    respawn: f64,
    dealt: f64,
    taken: f64,
    healed: f64,
    kills: u32,
    attacks: u32,
    regen_acc: f64,
    route: Route,
    fear_move: Option<fear::Movement>,
    stand: f64,
    moving: bool,
    pause_until: f64,
    unbalance_until: f64,
    counted: bool,
    in_total: bool,
    exempt_from_timeout_leak: bool,
    /// An enemy-side map device (wave_runtime::StageEnemies): it keeps its own tile outside the road rect and does
    /// not hold the battle open.
    fixed_device: bool,
    children: wave_runtime::Children,
    indexed: Option<(f64, f64)>,
    enemy_list_exit: Option<u32>,
    multi: bool,
    range_keys: Vec<u16>,
    base_keys: Vec<u16>,
    seen_extend: Option<(i32, i32)>,
    burn: f64,
    deployed_at: f64,
    last_attack_at: f64,
    exit_reason: Option<DeathReason>,
    last_hit_at: f64,
    fault: Option<String>,
}
/// Fields exposed through the actor's shared dereference.
#[derive(Debug, Default)]
pub struct ActorFields {
    pub content: ContentState,
    pub device: bool,
    /// Allied motion may be FLY (a flying summon), independently of the liftoff status.
    pub flying_ally: bool,
    pub x: f64,
    pub y: f64,
    pub dir: String,
    pub s: Stats,
    pub alive: bool,
    pub bonds: Vec<String>,
    pub hidden: bool,
    pub blocker: Option<usize>,
    pub buffs: Vec<Buff>,
    pub active: bool,
    pub time_left: f64,
}
impl std::ops::Deref for Actor {
    type Target = ActorFields;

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
    pub fn profession(&self) -> Option<&str> {
        self.op.as_ref().map(|op| op.profession.as_str())
    }
    /// Match the official morph pairing against the equipment installed on this operator.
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
        self.next_cast = now + self.interval();
    }

    pub fn skill_definition(&self) -> Option<&SkillContent> {
        self.op.as_ref()?.skill.as_ref()
    }

    pub fn redeployment_at(&self) -> f64 {
        self.respawn
    }
    pub fn skill_casts(&self) -> u32 {
        self.skill_casts
    }

    pub fn skill_begin_left(&self) -> f64 {
        self.begin_left
    }

    pub fn skill_points(&self) -> f64 {
        self.sp
    }
    pub fn unbalance_until(&self) -> f64 {
        self.unbalance_until
    }
    fn from_unit(c: Rc<UnitContent>, p: Tile, name: Value, buff_seq: &Rc<Cell<u64>>) -> Self {
        let mut u = Self::from_unit_base(c.clone(), p, name);
        u.buff_seq = Rc::clone(buff_seq);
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
        u
    }

    fn install_initial_trait(&mut self, c: &UnitContent) {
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

    fn put_roster_talent(&mut self, talent: &Talent, holder: usize) {
        let Talent::RosterPermanent {
            key,
            mods,
            characters,
            sourced,
        } = talent
        else {
            return;
        };
        if characters.is_empty()
            || self
                .character_id()
                .is_some_and(|id| characters.contains(&id))
        {
            self.put_permanent(key, mods, sourced.then_some(holder));
        }
    }
    pub fn new(key: String, p: Tile, base: Stats) -> Self {
        Self {
            key,
            home: p,
            fields: ActorFields {
                x: p.1 as f64,
                y: p.0 as f64,
                dir: "RIGHT".into(),
                s: base.clone(),
                ..ActorFields::default()
            },
            hp: Cell::new(base.hp),
            base,
            op_ready: f64::NEG_INFINITY,
            poll_block: None,
            poll_seq: None,
            casting: false,
            begin_left: 0.,
            begin_tick: 0,
            cast_end: None,
            cast_refund: 0,
            next_cast: f64::NEG_INFINITY,
            respawn: f64::INFINITY,
            stand: f64::NEG_INFINITY,
            strike_tick: 0,
            windup_on: false,
            cd_period: 0.,
            cast_open: None,
            attack_streak: None,
            attack_state_until: f64::NEG_INFINITY,
            moving: false,
            pause_until: f64::NEG_INFINITY,
            unbalance_until: f64::NEG_INFINITY,
            deployed_at: f64::NEG_INFINITY,
            last_attack_at: f64::NEG_INFINITY,
            last_hit_at: f64::NEG_INFINITY,
            ..Self::default()
        }
    }
    pub fn unit_content(&self) -> Option<&UnitContent> {
        self.op.as_deref()
    }
    /// Stored skill charges.
    pub fn charges(&self) -> usize {
        self.charges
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
    pub fn is_enemy(&self) -> bool {
        self.enemy.is_some()
    }
    pub fn in_attack_state(&self, now: f64) -> bool {
        self.windup_on
            || (self.enemy.is_some() && self.swinging && self.attack_cycle())
            || now < self.attack_state_until - 1e-9
    }
    pub fn attack_cycle(&self) -> bool {
        self.enemy
            .as_ref()
            .and_then(|d| d.attack_timing)
            .is_some_and(|t| t.cycle)
    }
    pub fn is_field_enemy(&self) -> bool {
        self.enemy.is_some() && !self.fixed_device
    }
    pub fn is_boss(&self) -> bool {
        self.is_enemy() && self.input["tag"] == "boss"
    }
    pub fn is_flying(&self) -> bool {
        self.enemy.as_ref().map_or(self.flying_ally, |enemy| {
            self.flag(Flag::Levitate)
                || (!self.flag(Flag::Groundbind) && (enemy.flying || self.flag(Flag::Float)))
        })
    }
    #[inline]
    pub fn tile(&self) -> Tile {
        (
            crate::math::round_to_i32(self.y),
            crate::math::round_to_i32(self.x),
        )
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
        self.cd
    }
    pub fn start_attack_interval(&mut self) {
        self.set_kit_cooldown(self.interval());
    }
    pub(crate) fn set_kit_cooldown(&mut self, cd: f64) {
        self.cd = cd;
        if self.cd_period > 0. {
            let iv = self.interval();
            self.cd_period = if cd > 0. && cd == iv { iv } else { 0. };
        }
    }
    pub fn atk_with_multiplier(&self, extra: f64) -> f64 {
        let cm = self.op.as_ref();
        (((self.base.atk.max(0.) + self.add(Attr::AtkFlat))
            * (1. + self.add(Attr::AtkPct) + extra).max(0.)
            + self.add(Attr::AtkFinal))
            * self.mul(Attr::AtkMul)
            * cm.map_or(1., |c| c.cultivate_atk))
        .max(0.)
    }
    pub fn interval(&self) -> f64 {
        // Divide base attack time by attack speed as a fraction of 100, clamping speed to 10 through 600.
        self.s.bat * 100. / self.s.aspd.clamp(10., 600.)
    }
    pub fn add(&self, k: Attr) -> f64 {
        self.attrs.sum[k as usize]
    }
    pub fn mul(&self, k: Attr) -> f64 {
        self.attrs.product[k as usize]
    }
    pub fn flag(&self, k: Flag) -> bool {
        let mut mask = 1 << k as u8;
        if matches!(k, Flag::Stun) {
            mask |= 1 << Flag::Sleep as u8;
        }
        self.attrs.flags & mask != 0
    }
    fn recalc(&mut self) {
        let previous_max_hp = self.fields.s.hp;
        self.attrs = Attributes::rebuild(&self.buffs);
        self.skill_cost_flat = self
            .buffs
            .iter()
            .filter_map(|b| Some(b.mods.get("spCostFlat")?.as_f64()? * b.stacks as f64))
            .sum();
        let cm = self.op.as_ref();
        let b = &self.base;
        let layers = |base: f64, add: Attr, pct: Attr, fin: Attr, mul: Attr| {
            ((base + self.add(add)) * (1. + self.add(pct)).max(0.) + self.add(fin)) * self.mul(mul)
        };
        let hp = (layers(
            b.hp.max(1.),
            Attr::HpFlat,
            Attr::HpPct,
            Attr::HpFinal,
            Attr::HpMul,
        ) * cm.map_or(1., |c| c.cultivate_hp))
        .max(1.);
        self.fields.s = Stats {
            hp,
            // one composition for ATK: `atk_with_multiplier` (also read by kits for a single-attack MULTIPLIER bonus)
            atk: self.atk_with_multiplier(0.),
            def: (layers(
                b.def.max(0.),
                Attr::DefFlat,
                Attr::DefPct,
                Attr::DefFinal,
                Attr::DefMul,
            ) * cm.map_or(1., |c| c.cultivate_def))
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
            .max(20.),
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
            regen: (b.regen.max(0.) + self.add(Attr::HpRegen)).max(0.)
                + self.add(Attr::HpRegenRatio).clamp(0., 1.) * hp,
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
        self.rescale_hp(previous_max_hp);
        self.reperiod_cooldown();
    }
    fn reperiod_cooldown(&mut self) {
        if self.cd_period > 0. && self.cd > 0. {
            let iv = self.interval();
            if (iv - self.cd_period).abs() > 1e-12 {
                let progress = (1. - self.cd / self.cd_period).clamp(0., 1.);
                self.cd = iv - progress * iv;
                self.cd_period = iv;
            }
        }
    }
    fn rescale_hp(&self, previous_max_hp: f64) {
        let max = self.s.hp;
        if self.alive && previous_max_hp > 0. && (previous_max_hp - max).abs() > 1e-9 {
            self.hp
                .set((self.hp.get() / previous_max_hp * max).clamp(0., max));
        }
    }
    pub fn set_current_hp(&mut self, hp: f64) {
        self.hp.set(hp.clamp(0., self.s.hp));
    }
    pub fn set_full(&mut self) {
        self.set_current_hp(self.s.hp);
    }
    /// Allocate an identity before insertion when a handler also stores it in its own state.
    pub fn assign_buff_seq(&self, buff: &mut Buff) -> u64 {
        if buff.seq == 0 {
            buff.seq = self.buff_seq.get() + 1;
            self.buff_seq.set(buff.seq);
        }
        buff.seq
    }

    pub fn put(&mut self, mut buff: Buff) {
        self.assign_buff_seq(&mut buff);
        let mut index = self.buffs.iter().position(|held| held.seq == buff.seq);
        if index.is_none() {
            let mut matching = self
                .buffs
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

    fn store_buff(&mut self, buff: Buff, index: Option<usize>) {
        let hp = buff.keep_current_hp.then(|| self.hp.get());
        if self.fault.is_none() {
            self.fault = buff.unknown_name();
        }
        if let Some(index) = index {
            self.fields.buffs[index] = buff;
        } else {
            self.fields.buffs.push(buff);
        }
        self.recalc();
        if let Some(hp) = hp {
            self.set_current_hp(hp);
        }
    }

    pub fn remove(&mut self, key: &str) {
        let index = self.buffs.iter().position(|buff| buff.key == key);
        self.remove_buff_at(index);
    }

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
    fn ready(&self, k: &SkillContent, time: f64, ignore_silence: bool) -> bool {
        self.charges > 0
            && !self.active
            && (ignore_silence || !self.flag(Flag::Silence))
            && !self.flag(Flag::Stun)
            && !(k.manual && time < self.op_ready - 1e-9)
    }
}

impl Field for &Buff {
    fn write(self, out: &mut impl Output) {
        out.array(8, |out| {
            out.field(self.key.as_str());
            out.field(self.source.map(|i| i + 1));
            out.field(self.stacks);
            out.field(Finite(if self.left.is_finite() {
                self.left
            } else {
                f64::INFINITY
            }));
            out.field(self.reference_mods().as_ref());
            out.field(&self.flags);
            out.field(self.shield);
            out.field(self.reference_absorption());
        });
    }
}

impl Field for (usize, &Actor) {
    fn write(self, out: &mut impl Output) {
        let (i, actor) = self;
        let kind = actor
            .op
            .as_ref()
            .and_then(|c| c.skill.as_ref())
            .map(|k| k.kind);
        let pending = actor.active && matches!(kind, Some(SkillKind::Instant | SkillKind::Charges));
        fn indices(v: &[usize]) -> Seq<impl ExactSizeIterator<Item = usize> + '_> {
            Seq(v.iter().map(|i| i + 1))
        }
        trace::row!(out;
            i + 1, actor.key.as_str(), actor.x, actor.y, actor.hp.get(), actor.sp,
            actor.charges, actor.active, actor.alive, actor.alive, actor.blocker.map(|n|n+1),
            indices(&actor.held), indices(&actor.commit), Seq(actor.buffs.iter()),
            actor.cd, indices(&actor.swing), actor.hidden, actor.burn, actor.dir.as_str(),
            Finite(actor.respawn), actor.seq, actor.aggro,
            (Finite(actor.time_left), actor.ammo, Finite(actor.op_ready), Finite(actor.next_cast), pending),
            (actor.element_gauge("neural"), actor.element_gauge("necrosis"), actor.element_gauge("apoptosis"), actor.element_gauge("erosion")),
            actor.enemy.as_ref().map(|_| (actor.route.leg, (!actor.route.path.is_empty()).then_some(actor.route.point), actor.route.wait)),
            (actor.dealt, actor.kills, actor.healed, actor.taken, actor.attacks),
            actor.swinging, Finite(actor.stand), actor.had_target
        );
    }
}

fn compile_spawn_route(grid: &Grid, route: &Value, start: Tile) -> SimResult<Route> {
    let clamp = |p: Tile| {
        (
            p.0.clamp(grid.rect[0], grid.rect[1]),
            p.1.clamp(grid.rect[2], grid.rect[3]),
        )
    };
    let mut legs = vec![];
    for cp in list(&route["checkpoints"]) {
        let (k, p, t) = if cp.is_array() {
            (&cp[0], &cp[1], &cp[1])
        } else {
            (&cp["type"], &cp["pos"], &cp["time"])
        };
        match k.as_str() {
            Some("MOVE") => legs.push(Leg::Move(clamp(tile(p)?), false)),
            Some("WAIT") => legs.push(Leg::Wait(t.as_f64().unwrap_or(0.))),
            Some("DISAPPEAR") => legs.push(Leg::Hide),
            Some("APPEAR") => legs.push(Leg::Appear(clamp(tile(p)?))),
            _ => return Err(format!("route checkpoint {cp}")),
        }
    }
    let mut stationary_end = None;
    let end = &route["end"];
    let end_tile = match tile(end) {
        Ok(end) => clamp(end),
        Err(reason) => match (legs.as_slice(), list(end)) {
            ([Leg::Wait(seconds)], [row, col]) if *seconds >= MAX_BATTLE_SECONDS => {
                let row = row
                    .as_f64()
                    .ok_or("bad row")?
                    .clamp(f64::from(grid.rect[0]), f64::from(grid.rect[1]));
                let col = col
                    .as_f64()
                    .ok_or("bad column")?
                    .clamp(f64::from(grid.rect[2]), f64::from(grid.rect[3]));
                stationary_end = Some((row, col));
                (row as i32, col as i32)
            }
            _ => return Err(reason),
        },
    };
    legs.push(Leg::Move(end_tile, true));
    Ok(Route {
        legs,
        start,
        patrol: route["patrol"] == true,
        stationary_end,
        ..Default::default()
    })
}

#[derive(Debug)]
struct Spawn {
    at: f64,
    input: Value,
    def: Rc<EnemyDef>,
    children: wave_runtime::Children,
    route: Route,
    counted: bool,
}
enum ShotImpact {
    Attack {
        id: u64,
        damage: attacks::FlyingAttack,
    },
    Skill {
        id: u64,
        on_hit: hooks::ProjectileOnHit,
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
    return_progress: Option<ReturnProgress>,
    /// A straight projectile that hits what it meets on the way (Battle::enemy_line_projectile).
    sweep: Option<Sweep>,
}
/// Each straight projectile checks for contact within its hit radius and hits each
/// unit at most once. The hit outcome determines whether the projectile continues.
struct Sweep {
    radius: f64,
    hit: Vec<usize>,
    on_meet: hooks::ProjectileMeet,
}
struct BossPool {
    max_hp: f64,
    hp: f64,
}

impl BossPool {
    fn hp(&self) -> f64 {
        self.hp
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
    credited_damage: f64,
}

pub struct Battle {
    buff_seq: Rc<Cell<u64>>,
    buff_snapshot: Vec<u64>,
    /// The automatic-cast poll's unit list, kept between polls so that it is not allocated five times a second.
    poll_units: Vec<usize>,
    /// A begin animation may be under way (set when one is entered, cleared by a begin_pass that finds none): the
    /// pass skips its scan otherwise.
    begin_pending: bool,
    /// Operators' wind-ups by actor index (Actor::windup_on says which are set).
    windups: Vec<Option<Windup>>,
    block_walks: Vec<movement::BlockWalk>,
    final_phase: Option<FinalPhase>,
    field: TeamField,
    unite: bool,
    regulation_hotfix: bool,
    count_regulation_deathrattles: bool,
    fault: Option<String>,
    registry: Registry,
    hooks: hooks::Hooks,
    retired_owners: Vec<usize>,
    stage_rules: Box<dyn StageRules>,
    actors: Vec<Actor>,
    n_ops: usize,
    operator_end: usize,
    added_allies: Vec<usize>,
    wave_tick_actors: Vec<usize>,
    bench_effects: Option<Rc<Value>>,
    devices: Vec<Actor>,
    seq: u32,
    grid: Grid,
    queue: VecDeque<Spawn>,
    shots: Vec<Shot>,
    next_skill_shot: u64,
    killed_in_total: u32,
    leaked_in_total: u32,
    content: ContentState,
    timers: Vec<Timer>,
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
    buckets: Vec<Vec<usize>>,
    occupied: Vec<u16>,
    before_attack: bool,
}
fn has_talent(actors: &[Actor], predicate: fn(&Talent) -> bool) -> bool {
    actors.iter().any(|actor| {
        actor
            .op
            .as_ref()
            .is_some_and(|unit| unit.talents.iter().any(predicate))
    })
}

fn check_combinations(actors: &[Actor]) -> SimResult<()> {
    if has_talent(actors, |t| {
        matches!(t, Talent::GroundRangeAttackSpeed { .. })
    }) {
        return Err("unsupported periodic range condition".into());
    }
    Ok(())
}

pub type LoadUnit = fn(&Value, &str) -> Result<UnitContent, String>;
pub type LoadEffects =
    fn(&Value, &Value, &[&Value], &Value, bool, bool) -> Result<PlayerEffects, String>;
pub type InstallLateGarrisons =
    fn(&mut Battle, usize, &Value, &Value, &Value, bool) -> SimResult<()>;
pub type LoadStage = fn(DeviceOwners, &Value, &Grid) -> Result<Box<dyn StageRules>, String>;

#[derive(Clone, Copy)]
pub struct Registry {
    pub unit: LoadUnit,
    pub unit_hooks: fn(&mut hooks::Hooks),
    pub effects: LoadEffects,
    pub effect_hooks: fn(&mut hooks::Hooks),
    pub late_garrisons: Option<InstallLateGarrisons>,
    pub waves: wave_runtime::WaveRegistry,
    pub stage: LoadStage,
}

impl Battle {
    pub fn battlefield(&self) -> &Grid {
        &self.grid
    }
    pub fn actors(&self) -> &[Actor] {
        &self.actors
    }
    pub fn uses_regulation_hotfix(&self) -> bool {
        self.regulation_hotfix
    }
    pub fn actor_mut(&mut self, index: usize) -> &mut Actor {
        &mut self.actors[index]
    }
    pub fn effects(&self) -> &PlayerEffects {
        &self.effects
    }
    pub fn effects_mut(&mut self) -> &mut PlayerEffects {
        &mut self.effects
    }
    /// Initial deployments see other operators in the starting rosters, including reserves.
    pub fn deployment_members(&self, initial: bool) -> impl Iterator<Item = (usize, &Actor)> {
        self.actors[..self.operator_end]
            .iter()
            .enumerate()
            .filter(move |(_, a)| {
                a.op.is_some() && a.token.is_none() && !a.removed && (initial || a.alive)
            })
    }
    pub fn operator_count(&self) -> usize {
        self.n_ops
    }
    pub fn dp_rate(&self) -> f64 {
        self.dp_rate
    }
    /// Battle second at which the wave schedule starts (`flags.leadIn`, 0 when absent).
    /// During the opening window, starting pieces deploy in staggered order (`2.0 + 0.1 * round` seconds),
    /// then cost generation unlocks 0.5 seconds before the wave schedule and auto-cast polls begin.
    pub fn lead_in(&self) -> f64 {
        self.lead_in
    }
    pub fn rng_draw(&mut self) -> f64 {
        self.rng.draw()
    }
    pub fn player_ids(&self) -> impl Iterator<Item = &str> {
        self.field.players.iter().map(|p| p.id.as_str())
    }

    pub fn progress(&self) -> [u32; 4] {
        [
            self.killed,
            self.total,
            self.total.min(self.killed_in_total + self.leaked_in_total),
            self.leaked,
        ]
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
            crate::spec_check::FieldData::recorded(data),
            effect,
        )
    }

    pub fn from_input(
        registry: Registry,
        spec: &BattleInput,
        data: crate::spec_check::FieldData,
        effect: &Value,
    ) -> SimResult<Self> {
        if !list(&data.stage["terrain"]).is_empty() && list(&data.stage["tileTerrain"]).len() != 399
        {
            return Err("missing tile terrain".into());
        }
        let mut grid = Grid::for_stage(spec.rect, data.stage)?;
        grid.load_enemy_starts(list(&data.stage["tileSpecialByCell"]));
        let final_field = spec.kind.is_final();
        let owners = DeviceOwners {
            players: spec.players,
            final_field,
            // The wire validator rejects top-level deviceOverrides.
            global: &Value::Null,
        };
        let stage_rules = (registry.stage)(owners, data.stage, &grid)?;
        let boss_portal_pickup = final_field
            && match &data.stage["bossPortalPickup"] {
                Value::Bool(enabled) => *enabled,
                // Older prepared inputs and season packs only carry tile markers.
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
                // MAP10's 盐坨子炮: an enemy-side unit built from the pack's device record (see wave_runtime::StageEnemies).
                // A pack without the record keeps the cannon out, as before.
                (_, wave_runtime::SALT_CANNON) => {
                    if let Some(cannon) = wave_runtime::salt_cannon(d, &grid)? {
                        stage_enemies.push(cannon);
                    }
                }
                // Present on stages without effect: no reader in the reference engine, or numbers that only
                // feed tile terrain (refused above).
                ("coldWind" | "mireController" | "tideController", _) => {}
                _ => return Err(format!("stage device {role} {key}")),
            }
        }
        let mut field = TeamField::from_input(spec)?;
        let shared = field.players.len() > 1;
        let regulation_hotfix = spec.version() == simcore_season::Season::VERSION;
        let mut actors = vec![];
        let buff_seq = Rc::new(Cell::new(0));
        let mut primary_effects = PlayerEffects::default();
        let mut effects_use_ground_paths = false;
        let bench_effects = spec
            .players
            .iter()
            .any(|p| !list(&p["bench"]).is_empty())
            .then(|| {
                Rc::new(json!({
                    "traits": effect["traits"], "units": effect["units"],
                    "equipment": effect["equipment"], "synergies": effect["synergies"],
                }))
            });

        for (slot, (player, pl)) in field.players.iter_mut().zip(spec.players).enumerate() {
            player.load_bench(pl, &data.roster["unit"]["bench"][slot], effect)?;
            if let Some(hand) = data.roster["unit"]["hand"][slot].as_object() {
                player.hand.clone_from(hand);
            }
            let first_actor = actors.len();
            player.roster_start = first_actor;
            let reserves = list(&pl["commandReserves"]);
            let board_len = list(&pl["units"]).len();
            let combined;
            let pl = if reserves.is_empty() {
                pl
            } else {
                // The reference includes reserves in the player's unit list before content is installed.
                let mut player = pl.clone();
                let mut units = list(&player["units"]).to_vec();
                units.extend_from_slice(reserves);
                player["units"] = Value::Array(units);
                player["commandReserves"] = Value::Null;
                combined = player;
                &combined
            };
            let rows = list(&data.roster["unit"]["units"][slot]);
            let defs = rows.iter().map(|r| &r["definition"]).collect::<Vec<_>>();
            let mut static_buffs = (registry.effects)(
                pl,
                effect,
                &defs,
                spec.mode,
                spec.layer_gains,
                regulation_hotfix,
            )?;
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
                let c = Rc::new((registry.unit)(r, content)?);
                let p = (num(input, "row", 0.) as i32, num(input, "col", 0.) as i32);
                let (p, dir) = player.map_unit(
                    p,
                    input["dir"].as_str().unwrap_or("RIGHT"),
                    input["abs"] == true,
                );
                if grid.inside(p) && !grid.combat_tile(p) {
                    return Err(format!("unit on prep slot {p:?}"));
                }
                let mut u = Actor::from_unit_base(c, p, r["definition"]["name"].clone());
                u.buff_seq = Rc::clone(&buff_seq);
                if input["kind"] != "token" {
                    let def = &r["definition"];
                    let own = resolved_unit_bonds(def).or_else(|| {
                        effect["units"][input["chessId"].as_str().unwrap_or("")]["synergies"]
                            .as_array()
                    });
                    u.fields.bonds.extend(
                        own.into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(str::to_owned),
                    );
                    u.apply_equipment_bonds(input, effect);
                }
                u.uid = input["uid"].clone();
                u.defer_deploy = i >= board_len;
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
            // installContent sets up kits in roster order before installing static effects.
            for i in 0..roster.len() {
                let Some(c) = roster[i].op.clone() else {
                    continue;
                };
                roster[i].install_initial_trait(&c);
                for t in &c.talents {
                    match t {
                        Talent::Permanent { key, mods } => roster[i].put_permanent(key, mods, None),
                        Talent::RosterPermanent { .. } => {
                            for (target, input) in roster.iter_mut().zip(list(&pl["units"])) {
                                if input["kind"] != "token" {
                                    target.put_roster_talent(t, first_actor + i);
                                }
                            }
                        }
                        _ => {}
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
                &mut actors[first_actor..],
                list(&pl["units"]),
                rows,
                list(&data.roster["token"][slot]),
            )?;
            check_combinations(&actors[first_actor..])?;
            for actor in &mut actors[first_actor..] {
                if let Some(token) = &mut actor.token {
                    token.owner += first_actor;
                }
            }
            if slot == 0 {
                primary_effects = static_buffs;
            } else {
                primary_effects.append_shared_hit_effects(&mut static_buffs, first_actor);
                player.effects = Some(static_buffs);
            }
        }
        let mut content = ContentState::default();
        if !stage_enemies.is_empty() {
            content.insert(wave_runtime::StageEnemies(stage_enemies));
        }
        if final_field {
            wave_runtime::prepare_boss_spawns(&mut content, spec, data, boss_portal_pickup);
        }
        if effects_use_ground_paths || actors.iter().any(Actor::uses_ground_path_tiles) {
            token_content::prepare_routes(&mut content, spec.spawns, data.stage)?;
        }

        let mut queue = vec![];
        let mut total = 0;
        for (row, input) in spec.spawns.iter().enumerate() {
            let d = Rc::new(enemy_for_spawn(
                &data.wave["wave"],
                spec.enemy_overrides,
                input,
                true,
                registry.waves.read_ability,
            )?);
            let route = if input["route"].is_object() {
                &data.wave["explicitRoutes"][row]
            } else {
                data.stage["routes"]
                    .get(num(input, "routeIndex", 0.) as usize)
                    .unwrap_or(&data.stage["routes"][0])
            };
            let start = tile(if input["pos"].is_array() {
                &input["pos"]
            } else {
                &route["start"]
            })?;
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
            let children = wave_runtime::prepare_children(
                &d,
                &data.wave["wave"],
                spec.enemy_overrides,
                &wave_runtime::child_mods(input, &content),
                registry.waves,
                &mut Vec::new(),
            )?;
            let counted = wave_runtime::spawn_counts(input, d.not_count_in_total);
            let count = num(input, "count", 1.)
                .floor()
                .clamp(1., wave_runtime::MAX_ALIVE_ENEMIES as f64) as usize;
            for j in 0..count {
                queue.push(Spawn {
                    // The wave's schedule starts `lead_in` seconds into the fight (see `Battle::lead_in`).
                    at: spec.lead_in.max(0.)
                        + num(input, "time", 0.).max(0.)
                        + j as f64 * num(input, "interval", 0.).max(0.),
                    input: input.clone(),
                    def: d.clone(),
                    children: children.clone(),
                    route: route.clone(),
                    counted,
                });
                if counted {
                    total += 1;
                    let owner = field.spawn_owner(input, f64::from(start.1));
                    field.players[owner].settlement.total += 1;
                }
            }
        }
        queue.sort_by(|a, b| a.at.total_cmp(&b.at));
        let n_ops = actors.len();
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
        map_units::prepare(&mut content, registry.unit, spec.players, data, effect)?;
        let mut battle = Self {
            buff_seq,
            buff_snapshot: Vec::new(),
            poll_units: Vec::new(),
            begin_pending: false,
            windups: Vec::new(),
            block_walks: Vec::new(),
            final_phase: final_field.then(|| FinalPhase {
                pool: spec.pool.map(|(hp, max_hp)| BossPool { hp, max_hp }),
                credited_damage: 0.,
            }),
            fault: None,
            registry,
            hooks: hooks::Hooks::build(registry.unit_hooks, registry.effect_hooks),
            retired_owners: Vec::new(),
            effects: primary_effects,
            actors,
            n_ops,
            operator_end: n_ops,
            added_allies: Vec::new(),
            wave_tick_actors: Vec::new(),
            bench_effects,
            devices,
            stage_rules,
            grid,
            queue: queue.into(),
            seq: 0,
            shots: vec![],
            next_skill_shot: 0,
            killed_in_total: 0,
            leaked_in_total: 0,
            content,
            timers: vec![],
            due_timers: vec![],
            timer_seq: 0,
            tick: 0,
            result: None,
            rng: Rng::new(spec.seed),
            time_limit: spec.time_limit,
            owner: field.players[0].id.clone(),
            field,
            unite: spec.kind == BattleKind::Unite,
            regulation_hotfix,
            count_regulation_deathrattles: regulation_hotfix
                || spec.version() == "act3autochess@V3_1",
            total,
            killed: 0,
            leaked: 0,
            leaks: vec![],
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
            start_cool: spec.start_cool,
            lead_in: spec.lead_in.max(0.),
            bottom_up: data.stage["bottomUp"] == true,
            occupied: Vec::new(),
            buckets: vec![vec![]; (targeting::ROWS * targeting::COLS) as usize],
            before_attack: false,
        };
        battle.install_field_accounting();
        battle.on_roster_setup();
        Ok(battle)
    }

    fn boss_pool(&self) -> Option<&BossPool> {
        self.final_phase.as_ref()?.pool.as_ref()
    }

    fn sync_bosses(&mut self) {
        if self.boss_pool().is_none() {
            return;
        }
        for actor in self.n_ops..self.actors.len() {
            let unit = &mut self.actors[actor];
            if unit.alive && unit.is_boss() {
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
        self.tick as f64 * DT
    }
    pub fn state(&self) -> Value {
        let mut out = trace::Json(Vec::with_capacity(1));
        self.write_state(&mut out);
        out.0.pop().unwrap()
    }
    fn write_state(&self, out: &mut impl Output) {
        out.array(5, |out| {
            out.field(self.tick);
            out.field(self.rng.0);
            out.field(Seq(self.actors.iter().enumerate()));
            out.field(Seq(self.shots.iter().map(|shot| {
                (
                    shot.source.map(|i| i + 1),
                    shot.target.map(|i| i + 1),
                    shot.x,
                    shot.y,
                    shot.tx,
                    shot.ty,
                    shot.speed,
                    shot.age,
                    shot.seq,
                    shot.hit_dead,
                )
            })));
            let next = self.queue.front();
            out.array(12, |out| {
                out.field(Seq(
                    (0..self.field.players.len()).map(|slot| self.field_dp(slot))
                ));
                out.field(self.killed);
                out.field(self.total);
                out.field(self.leaked);
                out.field(self.killed_in_total);
                out.field(self.leaked_in_total);
                out.field(self.seq);
                out.field(self.queue.len());
                out.field(next.map(|spawn| spawn.at));
                out.field(next.map(|spawn| &spawn.input["enemyKey"]));
                out.field(
                    self.timers
                        .iter()
                        .filter(|timer| timer.holds_battle())
                        .count(),
                );
                self.write_player_state(out);
            });
        });
    }
    pub fn dump(&self) -> Value {
        let kill_temp_layers = self
            .effects
            .state
            .get::<BleedSynergy>()
            .map_or(0., |bleed| bleed.kill_temp_layers);
        let actors=self.actors.iter().enumerate().map(|(i,a)|json!({
 "id":i+1,"defId":a.key,"uid":a.uid,"x":a.x,"y":a.y,"dir":a.dir,"hp":a.hp.get(),"alive":a.alive,
 "hidden":a.hidden,"deploySeq":a.seq,"atkCd":a.cd,"respawnAt":a.respawn,"blockedBy":a.blocker.map(|j|j+1),"blocking":ids(&a.held),
 "skill":{"sp":a.sp,"charges":a.charges,"active":a.active,"timeLeft":a.time_left,"ammoLeft":a.ammo,"opReadyAt":a.op_ready,"nextCastAt":a.next_cast},
 "buffs":a.buffs.iter().map(|b|json!({"key":b.key,"source":b.source.map(|j|j+1),"mods":b.reference_mods().as_ref(),"flags":b.flags,"timeLeft":b.left,"shieldCount":b.shield,"shield":b.reference_absorption()})).collect::<Vec<_>>(),
 "stats":{"dmg":a.dealt,"taken":a.taken,"heal":a.healed,"kills":a.kills,"attacks":a.attacks},
 "computed":{"maxHp":a.s.hp,"atk":a.s.atk,"def":a.s.def,"res":a.s.res,"aspd":a.s.aspd,"bat":a.s.bat,"blockCnt":a.s.block,"moveSpeed":a.s.speed},
 "route":{"legIdx":a.route.leg,"pts":a.route.path,"ptIdx":a.route.point,"waitLeft":a.route.wait},
 "burn":a.burn,"swing":a.swinging,"swingTargets":ids(&a.swing),"runtime":format!("{a:#?}")
 })).collect::<Vec<_>>();
        json!({"state":self.state(),"actors":actors,"dp":self.dp,"result":self.result,
 "pending":self.queue.iter().map(|s|json!([s.at,s.input])).collect::<Vec<_>>(),
 "projectiles":self.shots.iter().map(|p|json!({"source":p.source.map(|i|i+1),"target":p.target.map(|j|j+1),"x":p.x,"y":p.y,"speed":p.speed,"age":p.age,"kind":match &p.impact {ShotImpact::Attack{damage,..}=>damage.kind.key(), ShotImpact::Skill{..}=>"skill"}})).collect::<Vec<_>>(),
 "killTempLayers":kill_temp_layers,"timers":self.timers.iter().map(|t|format!("{t:?}")).collect::<Vec<_>>(),"time":self.time(),"rng":self.rng.0})
    }
    // The opening prefix is all allies. Enemy identity and ability are set before insertion.
    // Every later actor must enter here so blocking, healing, and wave ticks can find it.
    fn push_actor(&mut self, actor: Actor) {
        let index = self.actors.len();
        if !actor.is_enemy() {
            self.added_allies.push(index);
        } else if actor.enemy_ability().is_some() {
            self.wave_tick_actors.push(index);
        }
        self.actors.push(actor);
    }

    // Opening operators occupy a contiguous prefix. Later allies keep their original encounter order.
    fn allies(&self) -> impl Iterator<Item = (usize, &Actor)> {
        self.actors[..self.n_ops]
            .iter()
            .enumerate()
            .chain(self.added_allies.iter().map(|&i| (i, &self.actors[i])))
    }

    fn place_device(&mut self, mut actor: Actor, obstacle: bool) -> usize {
        actor.buff_seq = Rc::clone(&self.buff_seq);
        actor.fields.device = true;
        actor.device_obstacle = obstacle;
        actor.fields.alive = true;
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
        Some(unit)
    }

    /// Membership in battle.enemies, which retains fallen enemies until compaction.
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
            // Stagger starting deployments across the prespawn window, falling back to immediate
            // tick-0 landing whenever the remaining window cannot fit all drops before wave start.
            let window = (self.lead_in - COST_UNLOCK_BEFORE_WAVE).max(0.) as f32;
            let count = order.len();
            let step = if count <= 1 || window < CLIENT_FRAME {
                None
            } else {
                let max_interval = window / (count - 1) as f32;
                let seconds = (window / (count + 1) as f32).min(0.15).min(max_interval);
                let frames = (seconds / CLIENT_FRAME).round_ties_even().max(1.);
                let step = f64::from(frames) * DT;
                (step * (count - 1) as f64 <= self.lead_in - DT + 1e-9).then_some(step)
            };
            if let Some(interval) = step {
                self.prespawn(order.into_iter(), interval);
            } else {
                for i in order {
                    self.deploy(i, true);
                }
                self.finish_initial_aggro();
                self.finish_opening_after_deploy();
            }
        } else {
            for i in order {
                self.deploy(i, true);
            }
            self.finish_initial_aggro();
        }
    }
    fn prespawn(&mut self, mut order: std::vec::IntoIter<usize>, interval: f64) {
        // A failed drop or carried-down operator consumes no wait interval.
        while let Some(i) = order.next() {
            if self.deploy(i, true) {
                if self.unite && self.actors[i].is_operator() && self.actors[i].carry.down {
                    self.force_carried_exit(i);
                    continue;
                }
                if !order.as_slice().is_empty() {
                    self.after_effect(interval, true, move |b| b.prespawn(order, interval));
                    return;
                }
            }
        }
        self.finish_initial_aggro();
        self.finish_opening_after_deploy();
    }
    fn finish_opening_after_deploy(&mut self) {
        if self.unite {
            for i in 0..self.n_ops {
                let a = &self.actors[i];
                if a.is_operator() && a.alive && a.carry.down {
                    self.force_carried_exit(i);
                }
            }
        }
        // These existing listeners initialize a fully deployed roster; deployment hooks run per drop.
        self.on_battle_start();
        if self.unite {
            self.restore_carried_units();
        }
    }
    fn finish_initial_aggro(&mut self) {
        let mut tokens: Vec<_> = (0..self.actors.len())
            .filter(|&i| self.actors[i].alive && self.actors[i].token.is_some())
            .collect();
        tokens.sort_by_key(|&i| self.actors[i].seq);
        for i in tokens {
            self.seq += 1;
            self.actors[i].aggro = i64::from(self.seq);
        }
    }
    fn deploy(&mut self, i: usize, initial: bool) -> bool {
        self.deploy_at(i, initial, None, None)
    }

    fn deploy_at(
        &mut self,
        i: usize,
        initial: bool,
        tile: Option<Tile>,
        keep: Option<(f64, usize)>,
    ) -> bool {
        let a = &self.actors[i];
        if a.alive || a.removing {
            return false;
        }
        let mobile = a.mobile_summon();
        let tile = tile.unwrap_or_else(|| if mobile { a.tile() } else { a.rest_tile() });
        if !self.grid.inside(tile) {
            self.actors[i].removed = true;
            return false;
        }
        if !mobile && (!self.grid.combat_tile(tile) || self.reserved(tile, Some(i))) {
            return false;
        }
        if !mobile && !self.actors[i].is_summon() && !self.actors[i].is_device() {
            self.clear_deployment_overlap(tile);
        }
        let now = self.time();
        let c = self.actors[i].op.clone().unwrap();
        let u = &mut self.actors[i];
        if !mobile {
            u.fields.x = tile.1.into();
            u.fields.y = tile.0.into();
        }
        let first_deploy = u.seq == 0;
        u.clear_fallen_tile();
        u.fields.alive = true;
        u.reset_element_gauges();
        u.clear_deployment_discount();
        u.deployed_at = now;
        u.recalc();
        u.set_full();
        u.cd = 0.;
        if keep.is_some() {
            u.last_attack_at = f64::NEG_INFINITY;
        }
        self.seq += 1;
        u.seq = self.seq;
        u.aggro = i64::from(self.seq);
        if initial && u.poll_seq.is_none() {
            u.poll_seq = Some(i64::from(self.seq));
        }
        u.sp = 0.;
        u.fields.active = false;
        u.charges = 0;
        u.fields.time_left = 0.;
        u.ammo = 0;
        u.next_cast = f64::NEG_INFINITY;
        u.poll_block = None;
        u.begin_left = 0.;
        u.op_ready = if initial && self.lead_in > 0. {
            self.start_cool // shared seat poll deadline, independent of this piece's landing
        } else if initial {
            now + self.start_cool
        } else {
            f64::NEG_INFINITY
        };
        let carried_down =
            initial && self.unite && self.actors[i].is_operator() && self.actors[i].carry.down;
        self.card_cost_deployment_event(i, true);
        self.refresh_range(i);
        self.reset_unit_runtime(i);
        if let Some(k) = &c.skill {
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
            if !carried_down && (k.activate_on_deploy || k.kind == SkillKind::Passive) {
                self.activate(i, k);
            }
            let u = &mut self.actors[i];
            let cost = u.sp_cost(k);
            if let Some((sp, charges)) = keep
                && k.kind != SkillKind::Passive
                && !u.active
                && cost > 0.
            {
                u.charges = charges.min(k.charges);
                u.sp = if u.charges == k.charges {
                    cost
                } else {
                    sp.clamp(0., cost)
                };
            }
        }
        self.stage_rules.reset(&mut self.actors[i]);
        self.stage_rules.refresh(&mut self.actors[i], now);
        if !carried_down {
            for t in &c.talents {
                match t {
                    Talent::InitialDp(n) if initial => {
                        self.add_dp(i, *n);
                    }
                    Talent::DeployCostDiscount { cut, cap, every } if first_deploy || *every => {
                        self.discount_undeployed_guards(i, *cut, *cap);
                    }
                    _ => {}
                }
            }
            let deployment_sp = self.owner_deployment_sp(i);
            self.gain_skill_points(i, deployment_sp, SpSource::Init, SpGainOptions::IGNORE_LOCK);
            // Kits register their deploy callbacks before items and bands in installContent.
            self.on_deploy(i, initial);
        }
        true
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
        a.buff_seq = Rc::clone(&self.buff_seq);
        a.fields.alive = true;
        a.recalc();
        a.set_full();
        if let Some((x, y)) = position {
            a.fields.x = x;
            a.fields.y = y;
        }
        a.fixed_device = s.input["fixedDevice"] == true;
        if !a.fixed_device {
            let [r0, r1, c0, c1] = self.grid.rect.map(f64::from);
            a.fields.x = a.x.clamp(c0 - 0.5, c1 + 0.5);
            a.fields.y = a.y.clamp(r0 - 0.5, r1 + 0.5);
        }
        a.route = s.route;
        a.input = s.input;
        a.field_owner = Some(self.field.spawn_owner(&a.input, a.x));

        a.counted = s.counted;
        a.in_total = s.counted && position.is_none();
        a.unite_runtime = self.unite && position.is_some();
        a.children = s.children;
        self.seq += 1;
        a.seq = self.seq;
        a.enemy = Some(Rc::clone(&d));
        if let Some(pool) = self.boss_pool().filter(|_| a.is_boss()) {
            pool.sync_actor(&mut a);
        }
        self.stage_rules.refresh(&mut a, self.time()); // deploy priority 90 precedes enemy abilities
        if d.born_delay > 0. {
            // While in the entrance delay state, the enemy neither moves nor attacks,
            // but can still be blocked, targeted, and damaged while its cooldowns tick.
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
        // Unit kits install before player effects. Deploy hooks can then register
        // their own timers, followed by battleStart and the first scheduled phase.
        self.schedule_auras();
        // Devices register after the initial unit kits and before effects installed at battle start.
        if self.stage_rules.enabled() {
            self.hooks.on_tick.on(0, false, |battle, now| {
                for actor in &mut battle.actors {
                    battle.stage_rules.refresh(actor, now);
                }
            });
        }
        self.on_effect_setup();
        if self.lead_in > 0. {
            // Stage predefined enemies spawn before the staggered roster prespawn.
            self.spawn_stage_enemies();
        }
        self.start();
        if self.lead_in == 0. {
            self.spawn_stage_enemies();
            self.finish_opening_after_deploy();
        }
    }

    pub fn advance_tick(&mut self) {
        if self.result.is_some() || self.fault.is_some() {
            return;
        }
        let now = self.time();
        if self.tick == 0 {
            self.start_battle();
        }
        self.tick_unit_ground_aspd();
        self.run_timers();
        while self.queue.front().is_some_and(|s| s.at <= now + 1e-9) {
            let s = self.queue.pop_front().unwrap();
            self.spawn(s, None);
        }
        // Cost generation stays locked during initial prespawn and unlocks COST_UNLOCK_BEFORE_WAVE before waves start.
        if cost_rises(now, self.lead_in) {
            for slot in 0..self.field.players.len() {
                let next = self.dp_max.min(self.field_dp(slot) + self.dp_rate * DT);
                *self.field_dp_mut(slot) = next;
            }
        }
        let mut buff_snapshot = std::mem::take(&mut self.buff_snapshot);
        for i in 0..self.actors.len() {
            let u = &self.actors[i];
            if !u.alive {
                continue;
            }
            let enemy_callbacks = u
                .enemy_ability()
                .is_some_and(self.registry.waves.has_buff_callbacks);
            // JS snapshots from the first buff with work. Expiry or a pulse can replace later instances.
            let first = u
                .buffs
                .iter()
                .position(|buff| {
                    enemy_callbacks
                        || buff.left.is_finite()
                        || buff.ticker.is_some()
                        || buff.enemy_bleed.is_some()
                        || self.stage_rules.has_buff_pulse(&buff.key)
                })
                .unwrap_or(u.buffs.len());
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
                    .and_then(EnemyBleed::pulse)
                {
                    self.enemy_bleed_tick(i, amount);
                    let Some(index) = self.actors[i].buffs.iter().position(|buff| buff.seq == seq)
                    else {
                        continue;
                    };
                    at = index;
                }
                if self.actors[i].buffs[at].ticker.is_some() {
                    let mut calls = 0;
                    loop {
                        let b = &mut self.actors[i].fields.buffs[at];
                        let Some(t) = b.ticker.as_mut() else { break };
                        if !(t.interval > 0.) {
                            if calls == 0 {
                                let (tick, buff) = (t.tick, b.clone());
                                tick(self, i, &buff);
                            }
                            break;
                        }
                        if calls == 0 {
                            t.acc += DT;
                        }
                        if t.acc < t.interval - 1e-9 || calls == 8 {
                            break;
                        }
                        t.acc -= t.interval;
                        calls += 1;
                        let (tick, buff) = (t.tick, b.clone());
                        tick(self, i, &buff);
                        match self.actors[i].buffs.iter().position(|b| b.seq == seq) {
                            Some(index) => at = index,
                            None => break,
                        }
                    }
                    if !self.actors[i].buffs.get(at).is_some_and(|b| b.seq == seq) {
                        continue;
                    }
                }
                if let Some((amount, deepsea)) = self.stage_rules.pulse(&mut self.actors[i], at, DT)
                {
                    self.terrain_damage(i, amount, deepsea);
                    // Finish the current onTick buff even when its pulse just killed the bearer.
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
                // Resistance shortens the remaining time for eligible statuses.
                let step = if u.buffs[at].resistible {
                    DT / self.resist_scale(i)
                } else {
                    DT
                };
                let u = &mut self.actors[i];
                u.fields.buffs[at].left -= step;
                if u.buffs[at].left > 1e-9 {
                    continue;
                }
                let mut gone = u.fields.buffs.remove(at);
                u.recalc();
                if gone.flags["burstLock"] == true {
                    u.reset_element_gauges();
                }
                if let Some(next) = held_take_best(gone.tail.take(), now + 1e-6) {
                    let mut b = Buff::new(&gone.key, next.mods.clone());
                    b.left = next.until - now;
                    b.source = next.source;
                    b.catalogue_status = gone.catalogue_status;
                    if gone.catalogue_status && gone.key == "resist" {
                        b.ticker = Some(Self::resist_ticker());
                    }
                    b.value = Some(next.value);
                    b.tail = next.tail;
                    u.put(b);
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
            let u = &mut self.actors[i];
            if !u.alive {
                continue;
            }
            if u.s.regen > 0. && u.hp.get() < u.s.hp {
                u.regen_acc += u.s.regen * DT;
                if u.regen_acc >= 1. || u.hp.get() + u.regen_acc >= u.s.hp {
                    let amt = std::mem::take(&mut u.regen_acc);
                    let actual = self.heal(i, i, amt, true);
                    if self.field.players.len() > 1
                        && !self.actors[i].is_enemy()
                        && let Some(slot) = self.actors[i].field_owner
                    {
                        self.field.players[slot].settlement.heal += actual;
                    }
                }
            }
        }
        self.buff_snapshot = buff_snapshot;
        for i in 0..self.actors.len() {
            let a = &self.actors[i];
            let Some(c) = a.op.as_ref() else { continue };
            self.actors[i].commit = if a.alive
                && !a.flag(Flag::Stun)
                && !a.flag(Flag::Disarm)
                && !(a.cd > DT + 1e-9)
                && !(a.cd <= 0. && a.had_target == Some(false))
                && !self.no_attack(i)
                && !self.heals(i)
                && !c.profile.all_in_range
                && !(a.active && c.skill.as_ref().is_some_and(|k| k.attack.all_in_range))
                && self.unit_can_attack(i)
            {
                self.targets(i)
            } else {
                vec![]
            };
        }
        for i in self.n_ops..self.actors.len() {
            if self.actors[i].alive && self.actors[i].enemy.is_some() {
                self.enemy_turn(i);
                self.clamp_enemy_position(i);
            }
        }
        for a in &mut self.actors {
            a.enemy_list_exit = None;
            a.indexed = (a.alive && !a.hidden && a.enemy.is_some()).then_some((a.x, a.y));
        }
        self.build_enemy_index();
        let mut i = 0;
        while i < self.actors.len() {
            if self.actors[i].alive && self.actors[i].op.is_some() {
                self.ally_turn(i);
            }
            i += 1;
        }
        self.begin_pass();
        self.official_poll_pass();
        self.flights();
        for i in 0..self.operator_end {
            let a = &self.actors[i];
            if (i < self.n_ops || a.is_operator()) && !a.alive && a.respawn <= now + 1e-9 {
                self.redeploy_home(i, RedeployCost::BeforeDeploy);
            }
        }
        self.sync_bosses();
        for i in 0..self.operator_end {
            let actor = &self.actors[i];
            if actor.alive && (i < self.n_ops || actor.is_operator()) {
                self.unit_end_tick(i);
            }
        }
        self.on_tick(now);
        while let Some(owner) = self.retired_owners.pop() {
            let actor = &self.actors[owner];
            if !actor.alive && (actor.removed || actor.token.is_some_and(|token| token.removed)) {
                self.remove_actor_handlers(owner);
            }
        }
        if self.fault.is_none() {
            self.fault = self.actors.iter_mut().find_map(|a| a.fault.take());
        }
        if self.fault.is_some() {
            return;
        }
        self.tick += 1;
        let pool_hp = self.boss_pool().map(BossPool::hp);
        if pool_hp == Some(0.) {
            self.finish("cleared");
        } else if pool_hp.is_none()
            && self.queue.is_empty()
            && !self.timers.iter().any(|t| t.holds_battle())
            && !self
                .actors
                .iter()
                .any(|a| a.alive && a.enemy.is_some() && !a.fixed_device)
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

    fn match_credit(&self, i: usize, depth: u8) -> Value {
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
            "ownerId": a.field_owner.map(|slot| &self.field.players[slot].id),
            "uid": a.uid, "kind": kind, "defId": a.key,
            "def": {"tier": a.op.as_ref().map_or(0, |op| op.tier)}
        });
        if let Some(parent) = a.summon_owner().filter(|_| depth < 4) {
            credit["ownerUnit"] = self.match_credit(parent, depth + 1);
        }
        credit
    }

    // Project only the fields consumed by the reference's live uniteLeft helper.
    pub fn unite_view(&self) -> Value {
        let pending: Vec<_> = self
            .queue
            .iter()
            .map(|spawn| json!({"sourcePlayerId":spawn.input["sourcePlayerId"]}))
            .collect();
        let enemies: Vec<_> = self
            .actors
            .iter()
            .filter(|a| a.alive && a.is_enemy() && a.counted && !a.unite_runtime)
            .map(|a| {
                json!({
                    "alive":true,"counted":true,"sourcePlayerId":a.input["sourcePlayerId"],
                    "ownerId":a.field_owner.map(|slot| &self.field.players[slot].id),
                })
            })
            .collect();
        let per_player: serde_json::Map<_, _> = self
            .field
            .players
            .iter()
            .enumerate()
            .map(|(slot, p)| {
                (
                    p.id.clone(),
                    json!({"leaked":self.field_result(slot)["leaked"]}),
                )
            })
            .collect();
        json!({"pending":pending,"enemies":enemies,"perPlayer":per_player})
    }

    pub fn lose_boss_life(&mut self, amount: f64) {
        if amount > 0. {
            self.lp_loss += amount;
            if let Some(events) = &mut self.match_events {
                events.push(json!(["lpLoss", amount]));
            }
        }
    }

    pub fn provisional_result(&self) -> Value {
        self.build_result(None)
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
                end.push(json!({"id":i+1,"uid":a.uid,"defId":a.key,"alive":a.alive,"hpPct":if a.alive{(a.hp.get()/a.s.hp).clamp(0.,1.)}else{0.},"sp":(sp*100.).round()/100.,"skillActive":a.active && sk.is_some_and(|k|k.kind!=SkillKind::Passive)}));
            }
            *credited += a.kills;
        }
        let resolved = self.total.min(self.killed_in_total + self.leaked_in_total);
        let mut per_player = serde_json::Map::new();
        for (slot, (stats, end, credited)) in rosters.into_iter().enumerate() {
            let mut pp = self.field_result(slot);
            pp["unitsEnd"] = json!(end);
            pp["unitStats"] = json!(stats);
            pp["creditedKills"] = json!(credited);
            per_player.insert(self.field.players[slot].id.clone(), pp);
        }
        let mut result = json!({"time":(self.time()*1000.).round()/1000.,"reason":reason,"perPlayer":per_player,"killed":self.killed,"total":self.total,"resolved":resolved,"errors":0});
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
    fn the_cost_is_locked_until_half_a_second_before_the_schedule_starts() {
        // With a 3.9 s lead-in (solo round 14), DP stays locked during prespawn and unlocks at 3.4 s.
        assert!(!cost_rises(0., 3.9) && !cost_rises(3.3, 3.9));
        assert!(cost_rises(3.4, 3.9) && cost_rises(3.9, 3.9));
        // Without a lead-in, cost rises from the first tick.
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
        };
        let mut leader = Actor::default();
        leader.put(Buff::new("hp", json!({"hpPct":0.5})));
        pool.sync_actor(&mut leader);
        assert_eq!(leader.s.hp, 300.);
        assert_eq!(leader.hp.get(), 150.);

        assert_eq!(pool.damage(98.75), 98.75);
        assert_eq!(pool.hp(), 1.25);
        assert_eq!(pool.damage(0.5), 1.25);
        assert_eq!(pool.damage(1.), 0.);
        pool.sync_actor(&mut leader);
        assert_eq!(leader.hp.get(), 0.);
    }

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
        a.fields.alive = true;
        a.recalc();
        a.set_full();
        a
    }

    #[test]
    fn hp_sync_rescales_on_add_change_and_removal_without_any_read() {
        let mut a = unit(1000.);
        a.set_current_hp(500.);
        a.put(Buff::new("up", json!({"hpPct": 0.5})));
        // raw current HP, no getter that could sync: already 50 % of 1500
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
        a.fields.alive = false;
        a.put(Buff::new("x", json!({"hpPct": 1.0})));
        assert_eq!(a.current_hp(), 500.);
    }
}

#[cfg(test)]
mod attribute_layer_tests {
    use super::*;

    #[test]
    fn layers_05_e_03_all_attributes_compose_the_same_way() {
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
        a.fields.alive = true;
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
        a.fields.alive = true;
        a.put(Buff::new(
            "x",
            json!({"aspd": 80, "taunt": 5, "moveMul": 0.01}),
        ));
        assert_eq!(a.s.aspd, 100.); // raw 0 → 20, then + 80
        assert_eq!(a.interval(), 4.5);
        assert_eq!(a.s.taunt, 2.); // TAUNT_LEVEL −2..2
        assert_eq!(a.s.speed, 0.1); // MOVE_SPEED ≥ 0.1
        a.put(Buff::new("y", json!({"aspd": 900})));
        assert_eq!(a.s.aspd, 1000.); // the attribute has no maximum ...
        assert_eq!(a.interval(), 4.5 * 100. / 600.); // ... the interval formula caps it at 600
        a.put(Buff::new("z", json!({"massFlat": -1})));
        assert_eq!(a.mass(), -1.); // MASS_LEVEL unbounded
    }

    #[test]
    fn layers_05_e_03_multiplier_sum_floors_at_zero_and_final_scalers_multiply() {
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
        a.fields.alive = true;
        a.put(Buff::new("x", json!({"defPct": -0.8, "defFinal": 40})));
        a.put(Buff::new("y", json!({"defPct": -0.8, "defMul": 0.5})));
        a.put(Buff::new("z", json!({"defMul": 0.5})));
        // (100 × max(0, 1 − 1.6) + 40) × 0.5 × 0.5
        assert_eq!(a.s.def, 10.);
    }
}
