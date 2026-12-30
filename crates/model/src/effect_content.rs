use crate::{combat::{DeathReason, prd_constant}, json::list, rng::Rng, state::ContentState};
use serde_json::{Map, Value, json};
use std::any::TypeId;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Debug;

pub fn choice_id(entry: &Value) -> Option<&str> {
    let key = entry["key"].as_str()?.strip_prefix("choice:")?;
    Some(entry["data"]["effectId"].as_str().unwrap_or(key))
}

/// The morph pairing grants the other equipped items' bond IDs.
pub fn equipment_bond_grants<'a>(
    input: &'a Value,
    effect: &'a Value,
) -> impl Iterator<Item = &'a str> {
    let items = list(&input["items"])
        .iter()
        .filter_map(|item| item.as_str().or_else(|| item["id"].as_str()))
        .map(|id| &effect["equipment"][id]);
    let paired = items.clone().any(|item| item["membership_source"] == true);
    items
        .filter(move |item| paired && item["membership_source"] != true)
        .filter_map(|item| item["membership_bonus"].as_str())
        .filter(|id| !effect["synergies"][id].is_null())
}

#[derive(Debug, PartialEq)]
pub struct EffectBuff {
    pub key: String,
    pub mods: Value,
    pub flags: Value,
}

#[derive(Debug, Default)]
pub struct PlayerEffects {
    pub buffs: Vec<Vec<EffectBuff>>,
    pub layers: BondLayers,
    pub uses_ground_path_tiles: bool,
    pub state: ContentState,
    /// Effects whose listeners resolve the owning seat before reading this state.
    pub seat_state: ContentState,
}

/// Cap each layer count and
/// their combined total at 999.
pub const BOND_LAYER_CAP: f64 = 999.;

/// Track one player's bond layers in first-gain
/// order for settlement. Each active bond
/// holds separate fixed and temporary counts.
/// Clamp each count independently between zero and
/// 999 after a gain. During combat, effects use
/// the sum of both counts, capped at 999. Gaining
/// one kind of layer leaves the other count intact.
#[derive(Debug, Default)]
pub struct BondLayers {
    enabled: bool,
    /// A player's few bonds, by id.
    bonds: Vec<Bond>,
    gained: Map<String, Value>,
    used: BTreeMap<(String, String), f64>,
}

#[derive(Debug)]
struct Bond {
    id: String,
    active: bool,
    fixed: f64,
    /// Only an active bond holds temporary layers.
    temp: f64,
}

impl BondLayers {
    /// `bonds[id].tempLayers` carries temporary layers already held when the battle starts (联防 after the
    /// player's own battle).
    pub fn new(bonds: &Value, enabled: bool) -> Self {
        let number = |v: &Value| v.as_f64().unwrap_or(0.);
        let mut bonds: Vec<_> = bonds
            .as_object()
            .into_iter()
            .flatten()
            .map(|(id, b)| {
                let active = b["active"] == true;
                Bond {
                    id: id.clone(),
                    active,
                    fixed: number(&b["layers"]).max(0.),
                    temp: if active {
                        number(&b["tempLayers"]).floor().clamp(0., BOND_LAYER_CAP)
                    } else {
                        0.
                    },
                }
            })
            .collect();
        bonds.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        Self {
            enabled,
            bonds,
            ..Self::default()
        }
    }

    fn bond(&self, id: &str) -> Option<&Bond> {
        self.bonds.iter().find(|b| b.id == id)
    }

    /// Fixed (persistent) layers only.
    pub fn fixed(&self, id: &str) -> f64 {
        self.bond(id).map_or(0., |b| b.fixed)
    }

    /// Temporary layers held in this battle.
    pub fn temp(&self, id: &str) -> f64 {
        self.bond(id).map_or(0., |b| b.temp)
    }

    /// Add temporary layers only while the bond is active and the battle permits
    /// gains. Clamp the count to 0 through 999 and return the actual change.
    pub fn add_temp(&mut self, id: &str, amount: f64) -> f64 {
        if !self.enabled || !amount.is_finite() {
            return 0.;
        }
        let Some(bond) = self.bonds.iter_mut().find(|b| b.active && b.id == id) else {
            return 0.;
        };
        let before = bond.temp;
        bond.temp = (before + amount.floor()).clamp(0., BOND_LAYER_CAP);
        bond.temp - before
    }

    /// The temporary layers still held, for the settlement (`tempLayerGains`).
    pub fn temp_layers(&self) -> BTreeMap<&str, f64> {
        let held = self.bonds.iter().filter(|b| b.temp > 0.);
        held.map(|b| (b.id.as_str(), b.temp)).collect()
    }

    pub fn active_count(&self) -> usize {
        self.bonds.iter().filter(|b| b.active).count()
    }

    pub fn is_active(&self, id: &str) -> bool {
        self.bond(id).is_some_and(|b| b.active)
    }

    pub fn gains_enabled(&self) -> bool {
        self.enabled
    }

    /// Effects use the sum of fixed and temporary layers, capped at 999.
    pub fn live(&self, id: &str) -> f64 {
        self.live_excluding_temp(id, 0.)
    }

    /// Exclude pending battle-start grants before applying the combined cap.
    pub fn live_excluding_temp(&self, id: &str, pending: f64) -> f64 {
        let (fixed, temp) = self.bond(id).map_or((0., 0.), |b| (b.fixed, b.temp));
        let temp = temp - pending;
        if temp > 0. {
            (fixed + temp).min(BOND_LAYER_CAP.max(fixed))
        } else {
            fixed
        }
    }

    /// Remaining capacity in the independent fixed-layer count.
    pub fn room(&self, id: &str) -> f64 {
        let fixed = self
            .bond(id)
            .map(|b| b.fixed)
            .or_else(|| self.gained.get(id)?.as_f64())
            .unwrap_or(0.);
        (BOND_LAYER_CAP - fixed).max(0.)
    }

    pub fn request(
        &self,
        id: &str,
        amount: f64,
        require_active: bool,
        cap: Option<(&str, f64)>,
    ) -> f64 {
        if !self.enabled
            || id.is_empty()
            || !amount.is_finite()
            || self.room(id) == 0.
            || (require_active && !self.is_active(id))
        {
            return 0.;
        }
        let mut n = amount.floor().max(0.);
        if let Some((source, limit)) = cap.filter(|(_, limit)| limit.is_finite()) {
            let used = self
                .used
                .get(&(source.into(), id.into()))
                .copied()
                .unwrap_or(0.);
            n = n.min((limit.floor() - used).max(0.));
        }
        n
    }

    pub fn settle(
        &mut self,
        id: &str,
        requested: f64,
        adjusted: f64,
        room: f64,
        cap: Option<(&str, f64)>,
    ) -> f64 {
        if !(adjusted > 0. && adjusted.is_finite()) {
            return 0.;
        }
        let added = adjusted.min(room);
        if added <= 0. {
            return 0.;
        }
        let prev = self.gained.get(id).and_then(Value::as_f64).unwrap_or(0.);
        self.gained.insert(id.into(), json!(prev + added));
        if let Some(b) = self.bonds.iter_mut().find(|b| b.id == id) {
            b.fixed += added;
        }
        if let Some((source, _)) = cap.filter(|(_, limit)| limit.is_finite()) {
            *self.used.entry((source.into(), id.into())).or_default() += requested;
        }
        added
    }
}

#[derive(Debug)]
pub struct BleedSynergy {
    pub members: Vec<bool>,
    pub temp_per_kill: f64,
    pub kill_temp_layers: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HitModifiers {
    pub weak_damage: bool,
}

#[derive(Debug, Default)]
struct DeploymentSp(Vec<f64>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HookLease(u64);

struct HookOwners {
    owners: Vec<Option<HookLease>>,
    remove: fn(&mut ContentState, &[Option<HookLease>], HookLease),
}

impl Debug for HookOwners {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.owners.fmt(f)
    }
}

#[derive(Debug, Default)]
struct HookLeases {
    next: u64,
    installing: Option<HookLease>,
    by_type: BTreeMap<TypeId, HookOwners>,
}

fn add_typed_hook<T: Debug + 'static>(state: &mut ContentState, hook: T) {
    let hooks = state.get_or_default::<Vec<T>>();
    let len = hooks.len();
    hooks.push(hook);
    if let Some(leases) = state.get_mut::<HookLeases>() {
        let kind = TypeId::of::<T>();
        let current = leases.installing;
        if current.is_some() || leases.by_type.contains_key(&kind) {
            let entry = leases.by_type.entry(kind).or_insert_with(|| HookOwners {
                owners: vec![None; len],
                remove: |state, owners, lease| {
                    if let Some(hooks) = state.get_mut::<Vec<T>>() {
                        let mut owners = owners.iter();
                        hooks.retain(|_| owners.next().is_none_or(|owner| *owner != Some(lease)));
                    }
                },
            });
            entry.owners.push(current);
        }
    }
}

fn unload_typed_hooks(state: &mut ContentState, lease: HookLease) {
    let leases = state.get_or_default::<HookLeases>();
    let mut by_type = std::mem::take(&mut leases.by_type);
    by_type.retain(|_, entry| {
        if entry.owners.contains(&Some(lease)) {
            (entry.remove)(state, &entry.owners, lease);
            entry.owners.retain(|owner| *owner != Some(lease));
        }
        entry.owners.iter().any(Option::is_some)
    });
    state.get_or_default::<HookLeases>().by_type = by_type;
}

impl PlayerEffects {
    pub fn add_hook<T: Debug + 'static>(&mut self, hook: T) {
        add_typed_hook(&mut self.state, hook);
    }

    pub fn add_seat_hook<T: Debug + 'static>(&mut self, hook: T) {
        add_typed_hook(&mut self.seat_state, hook);
    }

    /// Scope typed listener registrations made by an existing installer.
    pub fn lease_hooks(&mut self, install: impl FnOnce(&mut Self)) -> HookLease {
        let leases = self.state.get_or_default::<HookLeases>();
        leases.next += 1;
        let lease = HookLease(leases.next);
        let prior = leases.installing.replace(lease);
        let prior_seat = self
            .seat_state
            .get_or_default::<HookLeases>()
            .installing
            .replace(lease);
        install(self);
        self.state.get_or_default::<HookLeases>().installing = prior;
        self.seat_state.get_or_default::<HookLeases>().installing = prior_seat;
        lease
    }

    pub fn unload_hooks(&mut self, lease: HookLease) {
        unload_typed_hooks(&mut self.state, lease);
        unload_typed_hooks(&mut self.seat_state, lease);
    }

    pub fn sort_hooks_by_key<T: Debug + 'static, K: Ord>(&mut self, key: impl Fn(&T) -> K) {
        let owners = self
            .state
            .get_mut::<HookLeases>()
            .and_then(|leases| leases.by_type.get_mut(&TypeId::of::<T>()));
        let Some(owners) = owners else {
            self.hooks_mut::<T>().sort_by_key(key);
            return;
        };
        let owners = std::mem::take(&mut owners.owners);
        let hooks = self.state.get_or_default::<Vec<T>>();
        let mut ordered: Vec<_> = std::mem::take(hooks).into_iter().zip(owners).collect();
        ordered.sort_by_key(|(hook, _)| key(hook));
        let (hooks, owners) = ordered.into_iter().unzip::<_, _, Vec<T>, Vec<_>>();
        self.state.insert(hooks);
        if let Some(entry) = self
            .state
            .get_or_default::<HookLeases>()
            .by_type
            .get_mut(&TypeId::of::<T>())
        {
            entry.owners = owners;
        }
    }

    pub fn hooks<T: Debug + 'static>(&self) -> &[T] {
        self.state.get::<Vec<T>>().map_or(&[], Vec::as_slice)
    }

    pub fn hooks_mut<T: Debug + 'static>(&mut self) -> &mut [T] {
        self.state
            .get_mut::<Vec<T>>()
            .map_or(&mut [], Vec::as_mut_slice)
    }

    pub fn seat_hooks<T: Debug + 'static>(&self) -> &[T] {
        self.seat_state.get::<Vec<T>>().map_or(&[], Vec::as_slice)
    }

    pub fn seat_hooks_mut<T: Debug + 'static>(&mut self) -> &mut [T] {
        self.seat_state
            .get_mut::<Vec<T>>()
            .map_or(&mut [], Vec::as_mut_slice)
    }

    pub fn grant_deployment_sp(&mut self, unit: usize, amount: f64) {
        let values = &mut self.state.get_or_default::<DeploymentSp>().0;
        values.resize(self.buffs.len(), 0.);
        values[unit] = amount;
    }

    pub fn deployment_sp(&self, unit: usize) -> f64 {
        self.state
            .get::<DeploymentSp>()
            .and_then(|v| v.0.get(unit))
            .copied()
            .unwrap_or_default()
    }

    pub fn hit_modifiers_mut(&mut self, unit: usize) -> &mut HitModifiers {
        let modifiers = self.state.get_or_default::<Vec<HitModifiers>>();
        modifiers.resize(self.buffs.len(), HitModifiers::default());
        &mut modifiers[unit]
    }

    pub fn hit_modifiers(&self, unit: usize) -> HitModifiers {
        let mut modifiers = self
            .state
            .get::<Vec<HitModifiers>>()
            .and_then(|v| v.get(unit))
            .copied()
            .unwrap_or_default();
        modifiers.weak_damage |= self
            .hooks::<WeakEquipment>()
            .iter()
            .any(|hook| hook.0 == unit);
        modifiers
    }

    /// Whether every listener here is of a kind that a shared field routes.
    pub fn supports_shared_field(&self) -> bool {
        !self.state.has_other_types(&[
            TypeId::of::<DeploymentSp>(),
            TypeId::of::<Vec<HitModifiers>>(),
            TypeId::of::<Vec<ColdOnDamage>>(),
            TypeId::of::<Vec<WeakEquipment>>(),
            TypeId::of::<DamageShare>(),
            TypeId::of::<BleedSynergy>(),
            TypeId::of::<Vec<OpeningExit>>(),
            TypeId::of::<Vec<ReviveOnExit>>(),
        ])
    }

    /// Project native hit reactions onto battle actor IDs. Deployment grants and hit modifiers stay in player-local
    /// state (`Battle::unit_hit_modifiers`).
    pub fn append_shared_hit_effects(&mut self, other: &mut Self, first_actor: usize) {
        if let Some(hooks) = other.state.get_mut::<Vec<ColdOnDamage>>() {
            let combined = self.state.get_or_default::<Vec<ColdOnDamage>>();
            combined.extend(std::mem::take(hooks).into_iter().map(|mut hook| {
                hook.unit += first_actor;
                hook
            }));
        }
    }

    pub fn layer_gains(&self) -> Value {
        Value::Object(self.layers.gained.clone())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WeakEquipment(pub usize);

#[derive(Clone, Copy, Debug)]
pub struct OpeningExit(pub usize);

#[derive(Debug)]
pub struct DamageShare {
    pub members: Vec<bool>,
    pub ratio: f64,
    pub thorns: Option<Thorns>,
}

impl DamageShare {
    /// An operator that joined from the bench shares damage and answers hits on its own cooldown.
    pub fn join(&mut self, unit: usize) {
        self.members.resize(unit + 1, false);
        self.members[unit] = true;
        if let Some(thorns) = &mut self.thorns {
            thorns.last_at.resize(unit + 1, f64::NEG_INFINITY);
        }
    }
}

#[derive(Debug)]
pub struct Thorns {
    pub layer_key: &'static str,
    pub base_damage: f64,
    pub damage_per_layer: f64,
    pub last_at: Vec<f64>,
    pub spacing: f64,
    pub fragile: Option<(f64, f64)>,
}

#[derive(Debug)]
pub struct SkillEndSp {
    pub bond: String,
    members: Vec<bool>,
    base_prob: f64,
    prob_per_stack: f64,
    milestone: Option<f64>,
    member_sp: f64,
    milestone_sp: f64,
}

impl SkillEndSp {
    pub fn new(
        bond: &str,
        members: Vec<bool>,
        base_prob: f64,
        prob_per_stack: f64,
        milestone: Option<f64>,
        member_sp: f64,
        milestone_sp: f64,
    ) -> Self {
        Self {
            bond: bond.into(),
            members,
            base_prob,
            prob_per_stack,
            milestone,
            member_sp,
            milestone_sp,
        }
    }

    pub fn is_member(&self, unit: usize) -> bool {
        self.members.get(unit) == Some(&true)
    }

    /// An operator that joined from the bench.
    pub fn join(&mut self, unit: usize) {
        self.members.resize(unit + 1, false);
        self.members[unit] = true;
    }

    /// At a living operator's skill end, roll once
    /// for both the member's SP gain and the powered
    /// layer bonus. Apply eligible gains separately,
    /// member first. Skip the roll if neither applies.
    pub fn on_skill_end(&self, unit: usize, layers: f64, rng: &mut Rng) -> [f64; 2] {
        let chance = (self.base_prob + self.prob_per_stack * layers).clamp(0.0, 1.0);
        let member = self.is_member(unit);
        let milestone = self.milestone.is_some_and(|level| layers >= level);
        if !(member || milestone) || rng.draw() >= chance {
            return [0.0, 0.0];
        }
        [
            if member { self.member_sp } else { 0.0 },
            if milestone { self.milestone_sp } else { 0.0 },
        ]
    }
}

#[derive(Debug)]
pub struct AttackShield {
    unit: usize,
    key: String,
    chance: f64,
}

impl AttackShield {
    pub fn new(unit: usize, key: String, chance: f64) -> Self {
        Self { unit, key, chance }
    }
    pub fn on_attack(&self, unit_index: usize, on_field: bool, rng: &mut Rng) -> Option<&str> {
        (self.unit == unit_index && on_field && rng.draw() < self.chance).then_some(&self.key)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DamageEvent {
    pub source: Option<usize>,
    pub credit: Option<usize>,
    pub target: usize,
    pub target_id: usize,
    pub enemy: bool,
    pub target_alive: bool,
    pub has_hp: bool,
    pub amount: f64,
    pub is_gauge: bool,
    pub is_hp_loss: bool,
}

#[derive(Debug)]
pub struct ConcealOnDamage {
    unit: usize,
    duration: f64,
    used: bool,
}

impl ConcealOnDamage {
    pub fn new(unit: usize, duration: f64) -> Self {
        Self {
            unit,
            duration,
            used: false,
        }
    }
    pub fn on_damage(&mut self, target: usize) -> Option<f64> {
        if self.used || target != self.unit {
            return None;
        }
        self.used = true;
        Some(self.duration)
    }
}

#[derive(Debug)]
enum ReviveTrigger {
    Shared {
        unit: usize,
        limit: i64,
        used: std::rc::Rc<std::cell::Cell<i64>>,
    },
    Guaranteed {
        unit: Option<usize>,
        left: i64,
    },
    Roll {
        eligible: Vec<bool>,
        bond: &'static str,
        probability: (f64, f64),
        sp: f64,
    },
}

#[derive(Debug)]
pub struct ReviveOnExit {
    priority: u8,
    trigger: ReviveTrigger,
}

impl ReviveOnExit {
    pub fn shared(
        priority: u8,
        unit: usize,
        limit: i64,
        used: std::rc::Rc<std::cell::Cell<i64>>,
    ) -> Self {
        Self {
            priority,
            trigger: ReviveTrigger::Shared { unit, limit, used },
        }
    }

    /// Ground operators entering after the roster snapshot can also trigger a field-wide roll.
    pub fn add_ground_operator(&mut self, actor: usize) {
        if let ReviveTrigger::Roll { eligible, .. } = &mut self.trigger {
            eligible.resize(actor + 1, false);
            eligible[actor] = true;
        }
    }

    pub fn guaranteed(priority: u8, unit: Option<usize>, left: i64) -> Self {
        Self {
            priority,
            trigger: ReviveTrigger::Guaranteed { unit, left },
        }
    }

    pub fn roll(
        priority: u8,
        eligible: Vec<bool>,
        bond: &'static str,
        probability: (f64, f64),
        sp: f64,
    ) -> Self {
        Self {
            priority,
            trigger: ReviveTrigger::Roll {
                eligible,
                bond,
                probability,
                sp,
            },
        }
    }

    pub fn priority(&self) -> u8 {
        self.priority
    }

    pub fn is_counted(&self) -> bool {
        !matches!(self.trigger, ReviveTrigger::Roll { .. })
    }

    /// SP the other operators gain when this bond effect ends.
    pub fn exit_sp(&self, unit: usize) -> f64 {
        match &self.trigger {
            ReviveTrigger::Roll { eligible, sp, .. } if eligible.get(unit) == Some(&true) => *sp,
            _ => 0.0,
        }
    }

    /// Call in priority order after exit bookkeeping. `answered` is true once an earlier revive stood the
    /// operator up or handed it a card. A revive is a card for the next spawn; a counted one spends its
    /// count as it hands the card out.
    pub fn on_exit(
        &mut self,
        unit: usize,
        reason: DeathReason,
        answered: bool,
        removed: bool,
        layers: &BondLayers,
        misses: &mut u32,
        rng: &mut Rng,
    ) -> bool {
        if answered || removed || matches!(reason, DeathReason::Raid | DeathReason::ForcedExit) {
            return false;
        }
        match &mut self.trigger {
            ReviveTrigger::Shared {
                unit: wearer,
                limit,
                used,
            } => {
                if unit != *wearer || used.get() >= *limit {
                    return false;
                }
                used.set(used.get() + 1);
                true
            }
            ReviveTrigger::Guaranteed {
                unit: recipient,
                left,
            } => {
                let granted = *left > 0 && recipient.is_none_or(|index| unit == index);
                if granted {
                    *left -= 1;
                }
                granted
            }
            // Every knock-out rolls.
            ReviveTrigger::Roll {
                eligible,
                bond,
                probability: (base, per_layer),
                ..
            } => {
                let constant = prd_constant(*base + *per_layer * layers.live(bond));
                if eligible.get(unit) != Some(&true) || constant <= 0. {
                    return false;
                }
                let passed = rng.draw() < f64::from(*misses + 1) * constant;
                *misses = if passed { 0 } else { *misses + 1 };
                passed
            }
        }
    }
}

#[derive(Debug)]
pub struct ColdOnDamage {
    unit: usize,
    duration: f64,
    seen: HashSet<usize>,
}

impl ColdOnDamage {
    pub fn first(unit: usize, duration: f64) -> Self {
        Self {
            unit,
            duration,
            seen: HashSet::new(),
        }
    }
    pub fn on_damage(&mut self, event: DamageEvent) -> Option<(usize, f64)> {
        if !event.enemy || event.amount.is_nan() || event.amount <= 0.0 {
            return None;
        }
        let triggered = (event.source == Some(self.unit) || event.credit == Some(self.unit))
            && self.seen.insert(event.target_id);
        triggered.then_some((self.unit, self.duration))
    }
}

/// The current skill replaces the opening preset's battle effect rows.
pub fn preset_rows<'a>(player: &Value, effects: &'a Value) -> Result<&'a [Value], String> {
    let band = player["bandId"].as_str().unwrap_or_default();
    let command = player["commandEffectId"].as_str().unwrap_or_default();
    if band.is_empty() && command.is_empty() {
        return Ok(&[]);
    }
    let record = if command.is_empty() {
        &effects["presets"][band]["buffs"]
    } else {
        &effects["effects"][command]
    };
    record.as_array().map(Vec::as_slice).ok_or_else(|| {
        format!("unsupported preset record (bandId={band}, commandEffectId={command})")
    })
}

pub fn is_map_grant(buff: &Value) -> bool {
    buff["key"] == "auto_chess_change_map"
}

pub struct MapGrant<'a> {
    at_least: bool,
    threshold: u64,
    pub aliases: Vec<(&'a str, bool)>,
}

impl MapGrant<'_> {
    pub fn applies(&self, golden: u64) -> bool {
        if self.at_least {
            golden >= self.threshold
        } else {
            golden <= self.threshold
        }
    }
}

pub fn map_grant<'a>(buff: &'a Value, effects: &Value) -> Result<Option<MapGrant<'a>>, String> {
    if !is_map_grant(buff) {
        return Ok(None);
    }
    if !buff["bbKey"].is_null() {
        return Err(format!("unexpected battle key {}", buff["bbKey"]));
    }
    let params = buff["p"].as_object().ok_or("missing map parameters")?;
    let at_least = match buff["p"]["common_condition"].as_str() {
        Some("condition_golden_chess_ge") => true,
        Some("condition_golden_chess_le") => false,
        _ => {
            return Err(format!(
                "unknown condition {}",
                buff["p"]["common_condition"]
            ));
        }
    };
    let threshold = buff["p"]["cnt"]
        .as_u64()
        .ok_or("invalid golden chess threshold")?;
    let mut aliases = Vec::new();
    for (alias, value) in params {
        if matches!(alias.as_str(), "cnt" | "common_condition") {
            continue;
        }
        let Some((unit, slot)) = alias.split_once('#') else {
            return Err(format!("invalid map alias {alias:?}"));
        };
        if !matches!(unit, "char_605_cmedic" | "char_613_acmedc")
            || !matches!(slot, "1" | "2_multi_only" | "3" | "4_multi_only")
            || !effects["mapUnits"][unit].is_object()
        {
            return Err(format!("unsupported map alias {alias}"));
        }
        let visible = match value.as_u64() {
            Some(0) => false,
            Some(1) => true,
            _ => return Err(format!("invalid visibility for {alias}: {value}")),
        };
        aliases.push((alias.as_str(), visible));
    }
    if aliases.is_empty() {
        return Err("missing map aliases".into());
    }
    Ok(Some(MapGrant {
        at_least,
        threshold,
        aliases,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marked_attack_draws_even_with_certain_result() {
        let mut rng = Rng::new(7);
        let untouched = rng.0;
        let shield = AttackShield {
            unit: 1,
            key: "command:shield:3".into(),
            chance: 1.0,
        };
        assert_eq!(shield.on_attack(0, true, &mut rng), None);
        assert_eq!(shield.on_attack(1, false, &mut rng), None);
        assert_eq!(rng.0, untouched);
        assert_eq!(
            shield.on_attack(1, true, &mut rng),
            Some("command:shield:3")
        );
        assert_ne!(rng.0, untouched);
    }

    #[test]
    fn revive_attempt_and_success_use_distinct_state() {
        let mut rng = Rng::new(7);
        let mut misses = 0;
        let mut layers = BondLayers::new(&json!({"bond":{"active":true,"layers":0}}), true);
        let mut counted = ReviveOnExit {
            priority: 13,
            trigger: ReviveTrigger::Guaranteed {
                unit: Some(0),
                left: 1,
            },
        };
        let mut rolled = ReviveOnExit {
            priority: 10,
            trigger: ReviveTrigger::Roll {
                eligible: vec![true],
                bond: "bond",
                probability: (0., 0.01),
                sp: 5.0,
            },
        };
        for reason in [DeathReason::Raid, DeathReason::ForcedExit] {
            assert!(!counted.on_exit(0, reason, false, false, &layers, &mut misses, &mut rng));
        }
        // the one counted revive is spent as its card is handed out
        assert!(counted.on_exit(0, DeathReason::Retreat, false, false, &layers, &mut misses, &mut rng));
        assert!(!counted.on_exit(0, DeathReason::Killed, false, false, &layers, &mut misses, &mut rng));
        assert_eq!(rolled.exit_sp(0), 5.0);
        assert!(!rolled.on_exit(0, DeathReason::Killed, false, false, &layers, &mut misses, &mut rng));
        layers.settle("bond", 100., 100., 999., None);
        assert!(rolled.on_exit(0, DeathReason::Killed, false, false, &layers, &mut misses, &mut rng));
        assert!(rolled.on_exit(0, DeathReason::Retreat, false, false, &layers, &mut misses, &mut rng));
        assert!(!rolled.on_exit(0, DeathReason::Raid, false, false, &layers, &mut misses, &mut rng));
        // A knock-out an earlier revive already answered does not roll.
        let after_roll = rng.0;
        assert!(!rolled.on_exit(0, DeathReason::Killed, true, false, &layers, &mut misses, &mut rng));
        assert_eq!(rng.0, after_roll);
    }

    // The chance climbs with each miss and is back at the start after a success, whoever falls and in between fields.
    #[test]
    fn revive_rolls_share_one_climbing_chance() {
        let layers = BondLayers::new(&json!({"bond":{"active":true,"layers":0}}), true);
        let mut rolled = ReviveOnExit::roll(10, vec![true, true], "bond", (0.18, 0.004), 0.);
        let longest = (1. / prd_constant(0.18)).ceil() as u32;
        let (mut rng, mut misses, mut passed, mut gap) = (Rng::new(7), 0, 0, 0);
        for i in 0..100_000 {
            gap += 1;
            if rolled.on_exit(i % 2, DeathReason::Killed, false, false, &layers, &mut misses, &mut rng) {
                (passed, gap) = (passed + 1, 0);
            }
            assert!(gap < longest);
            assert_eq!(misses, gap);
        }
        assert!((17_700..18_300).contains(&passed), "{passed}");
    }

    // at 40+ layers a member's +12 and the all-operator +15 come from one shared Dice.
    #[test]
    fn swift_gains_share_one_roll() {
        let swift = SkillEndSp::new(
            "swiftShip",
            vec![true, false],
            0.5,
            0.0,
            Some(40.0),
            12.0,
            15.0,
        );
        let mut both = 0;
        for seed in 1..400 {
            let mut rng = Rng::new(seed);
            let start = rng.0;
            match swift.on_skill_end(0, 40.0, &mut rng) {
                [12.0, 15.0] => both += 1,
                [0.0, 0.0] => {}
                other => panic!("split gains {other:?}"),
            }
            let mut again = Rng::new(seed);
            again.draw();
            assert_eq!(rng.0, again.0, "one draw per skill end (start {start})");
        }
        assert!(both > 0);
        // A non-member at 40+ layers rolls once for +15; below 40 it does not roll at all.
        let mut rng = Rng::new(9);
        let gains = swift.on_skill_end(1, 40.0, &mut rng);
        assert!(gains == [0.0, 15.0] || gains == [0.0, 0.0]);
        let mut rng = Rng::new(9);
        assert_eq!(swift.on_skill_end(1, 39.0, &mut rng), [0.0, 0.0]);
        assert_eq!(rng.0, Rng::new(9).0);
    }

    #[test]
    fn skill_layer_gains_use_live_milestone_and_per_source_budget() {
        let mut effects = PlayerEffects::default();
        effects.state.insert(SkillEndSp::new(
            "swiftShip",
            vec![true, false],
            1.0,
            0.0,
            Some(999.0),
            2.0,
            3.0,
        ));
        effects.layers =
            BondLayers::new(&json!({"swiftShip":{"active":true,"layers":998.0}}), true);
        let mut rng = Rng::new(7);
        assert_eq!(
            effects.state.get::<SkillEndSp>().unwrap().on_skill_end(
                1,
                effects.layers.live("swiftShip"),
                &mut rng
            ),
            [0.0, 0.0]
        );
        let cap = Some(("unit0", 2.0));
        let requested = effects.layers.request("swiftShip", 2., true, cap);
        assert_eq!(requested, 2.);
        effects.layers.settle(
            "swiftShip",
            requested,
            requested,
            effects.layers.room("swiftShip"),
            cap,
        );
        assert_eq!(effects.layers.request("swiftShip", 1., true, cap), 0.);
        assert_eq!(effects.layer_gains(), json!({"swiftShip": 1.0}));
        assert_eq!(
            effects.state.get::<SkillEndSp>().unwrap().on_skill_end(
                1,
                effects.layers.live("swiftShip"),
                &mut rng
            ),
            [0.0, 3.0]
        );
    }

    #[test]
    fn damage_hooks_use_instance_and_credit_rules() {
        let mut first = ColdOnDamage::first(0, 2.);
        let hit = DamageEvent {
            source: None,
            credit: Some(0),
            target: 2,
            target_id: 3,
            enemy: true,
            target_alive: true,
            has_hp: false,
            amount: 1.0,
            is_gauge: false,
            is_hp_loss: false,
        };
        assert_eq!(first.on_damage(hit), Some((0, 2.0)));
        assert_eq!(first.on_damage(hit), None);
        let mut disguise = ConcealOnDamage {
            unit: 2,
            duration: 15.0,
            used: false,
        };
        assert_eq!(disguise.on_damage(1), None);
        assert_eq!(disguise.on_damage(2), Some(15.0));
        assert_eq!(disguise.on_damage(2), None);
    }
}
