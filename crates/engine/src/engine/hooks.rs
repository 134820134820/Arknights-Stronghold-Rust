use super::*;
pub use super::presence::Watch;
use std::cell::Cell;

#[derive(Clone, Debug)]
pub struct Subscription(Rc<Cell<bool>>);
impl Subscription {
    pub fn remove(&self) {
        self.0.set(true);
    }
}

struct Listener<F> {
    callback: F,
    owner: Option<usize>,
    priority: i32,
    once: bool,
    handle: Subscription,
    rest: Option<Rest>,
}

/// Lets a listener sleep: until something in `watch` changes from what it last ran at, or its time comes.
#[derive(Clone)]
struct Rest {
    watch: Watch,
    seen: Cell<u64>,
    /// What its last call returned.
    wake: Rc<Cell<f64>>,
}

impl Rest {
    #[inline]
    fn asleep(&self, b: &Battle, now: f64) -> bool {
        now < self.wake.get() - 1e-6 && self.seen.get() == self.watch.count(&b.buff_seq)
    }
}

/// For a `TickEvent::when` listener: nothing but a change wakes it.
pub const ON_CHANGE: f64 = f64::INFINITY;

pub struct Event<F>(Rc<Vec<Listener<F>>>);
impl<F> Default for Event<F> {
    fn default() -> Self {
        Self(Rc::new(vec![]))
    }
}
impl<F: Clone> Clone for Listener<F> {
    fn clone(&self) -> Self {
        Self {
            callback: self.callback.clone(),
            owner: self.owner,
            priority: self.priority,
            once: self.once,
            handle: self.handle.clone(),
            rest: self.rest.clone(),
        }
    }
}
impl<F: Copy> Event<F> {
    pub fn on(&mut self, priority: i32, once: bool, callback: F) -> Subscription {
        self.subscribe(None, priority, once, callback)
    }
    pub fn on_owned(
        &mut self,
        owner: usize,
        priority: i32,
        once: bool,
        callback: F,
    ) -> Subscription {
        self.subscribe(Some(owner), priority, once, callback)
    }
}

impl<F: Clone> Event<F> {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn snapshot(&self) -> Rc<Vec<Listener<F>>> {
        Rc::clone(&self.0)
    }

    fn remove_owner(&mut self, owner: usize) {
        for listener in self
            .0
            .iter()
            .filter(|listener| listener.owner == Some(owner))
        {
            listener.handle.remove();
        }
        Rc::make_mut(&mut self.0).retain(|listener| !listener.handle.0.get());
    }
    fn subscribe(
        &mut self,
        owner: Option<usize>,
        priority: i32,
        once: bool,
        callback: F,
    ) -> Subscription {
        self.listen(owner, priority, once, None, callback)
    }
    fn listen(
        &mut self,
        owner: Option<usize>,
        priority: i32,
        once: bool,
        rest: Option<Rest>,
        callback: F,
    ) -> Subscription {
        let handle = Subscription(Rc::new(Cell::new(false)));
        let list = Rc::make_mut(&mut self.0);
        list.retain(|h| !h.handle.0.get());
        let i = list.partition_point(|h| h.priority >= priority);
        list.insert(
            i,
            Listener {
                callback,
                owner,
                priority,
                once,
                handle: handle.clone(),
                rest,
            },
        );
        handle
    }
}

pub struct RecoveryEvent<F> {
    listeners: Event<F>,
    observers: Vec<(Subscription, fn(&Actor) -> bool)>,
}

impl<F> Default for RecoveryEvent<F> {
    fn default() -> Self {
        Self {
            listeners: Event::default(),
            observers: vec![],
        }
    }
}

impl<F: Copy> RecoveryEvent<F> {
    /// Observe each recovery event for every actor.
    pub fn observe_all(&mut self, priority: i32, once: bool, callback: F) -> Subscription {
        self.observe(priority, once, callback, |_| true)
    }
    fn observe(
        &mut self,
        priority: i32,
        once: bool,
        callback: F,
        applies: fn(&Actor) -> bool,
    ) -> Subscription {
        let handle = self.listeners.subscribe(None, priority, once, callback);
        self.observers.retain(|(h, _)| !h.0.get());
        self.observers.push((handle.clone(), applies));
        handle
    }

    pub(super) fn observes(&self, actor: &Actor) -> bool {
        self.observers
            .iter()
            .any(|(h, applies)| !h.0.get() && applies(actor))
    }

    fn snapshot(&self) -> Rc<Vec<Listener<F>>> {
        self.listeners.snapshot()
    }

    fn remove_owner(&mut self, owner: usize) {
        self.listeners.remove_owner(owner);
        self.observers.retain(|(h, _)| !h.0.get());
    }
}

type HealCallback = fn(&mut Battle, Option<usize>, usize, &mut f64, HealOptions);
type HpCallback = fn(&mut Battle, usize, &mut f64);

impl RecoveryEvent<HealCallback> {
    pub fn modifier(
        &mut self,
        owner: impl Into<Option<usize>>,
        priority: i32,
        callback: HealCallback,
    ) -> Subscription {
        self.listeners
            .subscribe(owner.into(), priority, false, callback)
    }
}

impl RecoveryEvent<HpCallback> {
    pub fn for_kit<T: 'static>(&mut self, priority: i32, callback: HpCallback) -> Subscription {
        self.observe(priority, false, callback, |a| {
            a.unit_config::<T>().is_some()
        })
    }
}

macro_rules! capturing_event {
    ($name:ident($($arg:ty),*)) => {
        #[derive(Default)]
        pub struct $name(Event<Rc<dyn Fn(&mut Battle, $($arg),*)>>);

        impl $name {
            pub fn on(
                &mut self,
                priority: i32,
                once: bool,
                callback: impl Fn(&mut Battle, $($arg),*) + 'static,
            ) -> Subscription {
                self.0.subscribe(None, priority, once, Rc::new(callback))
            }

            pub fn on_owned(
                &mut self,
                owner: usize,
                priority: i32,
                once: bool,
                callback: impl Fn(&mut Battle, $($arg),*) + 'static,
            ) -> Subscription {
                self.0.subscribe(Some(owner), priority, once, Rc::new(callback))
            }

            fn remove_owner(&mut self, owner: usize) {
                self.0.remove_owner(owner);
            }

            fn snapshot(&self) -> Rc<Vec<Listener<Rc<dyn Fn(&mut Battle, $($arg),*)>>>> {
                self.0.snapshot()
            }
        }
    };
}

capturing_event!(AttackEvent(usize, &[usize], bool, Option<(AttackCast, &[(usize, u32)])>));
capturing_event!(TickEvent(f64));
capturing_event!(BlockEvent(usize, usize));

impl TickEvent {
    /// Call `run` at the end of a frame in which something in `watch` has changed since its last call, and once the
    /// time that call returned has come (`ON_CHANGE`: never; the time it was given: the next frame too).
    /// `watch` has to name all that `run` reads besides the clock; what `Watch` has no part for belongs in a listener of
    /// every frame (`on`). `Battle::audit` calls it in the other frames too, and checks that it does nothing and still
    /// names the same time.
    #[track_caller]
    pub fn when(
        &mut self,
        owner: impl Into<Option<usize>>,
        priority: i32,
        watch: Watch,
        run: impl Fn(&mut Battle, f64) -> f64 + 'static,
    ) -> Subscription {
        let place = std::panic::Location::caller();
        let wake = Rc::new(Cell::new(f64::NEG_INFINITY));
        let rest = Rest {
            watch,
            seen: Cell::default(),
            wake: Rc::clone(&wake),
        };
        let call = move |b: &mut Battle, now: f64| {
            if !b.hooks.idle {
                wake.set(run(b, now));
                return;
            }
            let state = |b: &Battle| (b.buff_seq.revision(), Watch::HEALTH.count(&b.buff_seq));
            let before = state(b);
            let next = run(b, now);
            if before != state(b) || next < wake.get() - 1e-6 {
                b.fault.get_or_insert_with(|| format!("listener that depends on more than it watches: {place}"));
            }
        };
        self.0.listen(owner.into(), priority, false, Some(rest), Rc::new(call))
    }

    /// `when` for a listener that does not depend on the clock.
    #[track_caller]
    pub fn watch(
        &mut self,
        owner: impl Into<Option<usize>>,
        watch: Watch,
        run: impl Fn(&mut Battle, f64) + 'static,
    ) -> Subscription {
        self.when(owner, 0, watch, move |b, now| {
            run(b, now);
            ON_CHANGE
        })
    }
}

type SkillTick = fn(&mut Battle, usize, &SkillContent);

#[derive(Default)]
pub struct SkillTickEvent {
    rules: Vec<(fn(&Actor, &SkillContent) -> bool, SkillTick)>,
    units: Vec<Option<Event<SkillTick>>>,
}

impl SkillTickEvent {
    pub fn when(&mut self, matches: fn(&Actor, &SkillContent) -> bool, run: SkillTick) {
        self.rules.push((matches, run));
    }

    pub fn on_kit<T: 'static>(&mut self, run: SkillTick) {
        self.when(|a, _| a.unit_config::<T>().is_some(), run);
    }

    pub fn for_unit(&mut self, unit: usize, run: SkillTick) -> Subscription {
        Self::route(&mut self.units, unit).on_owned(unit, 0, false, run)
    }

    fn route(units: &mut Vec<Option<Event<SkillTick>>>, unit: usize) -> &mut Event<SkillTick> {
        if units.len() <= unit {
            units.resize_with(unit + 1, || None);
        }
        units[unit].get_or_insert_default()
    }

    pub(super) fn bind(&mut self, unit: usize, actor: &Actor) {
        let Some(skill) = actor.skill_definition() else {
            return;
        };
        for &(matches, run) in &self.rules {
            if matches(actor, skill) {
                Self::route(&mut self.units, unit).on(0, false, run);
            }
        }
    }

    fn remove_owner(&mut self, unit: usize) {
        if let Some(Some(event)) = self.units.get_mut(unit) {
            event.remove_owner(unit);
        }
    }
}

#[path = "damage_routes.rs"]
mod damage_routes;
pub use damage_routes::*;

// Rc snapshots permit a nested hit to re-enter the same event. Registration never changes the
// current dispatch; removing a subscription skips its remaining calls, including in the snapshot.
macro_rules! events {
    ($( $(#[$attr:meta])* $vis:vis $name:ident($($arg:ident : $ty:ty),*) $(= $event:ty)? $([ $source:expr, $target:expr ])? ),* $(,)?) => {
        #[derive(Default)]
        pub struct Hooks {
            $($vis $name: events!(@event (fn(&mut Battle,$($ty),*)) $($event)?),)*
            // Only set during unit registration. Custom registries remain unrestricted.
            kits: Option<Vec<u64>>,
            depth: usize,
            owner: Option<usize>,
            stopped: [bool; 32],
            /// The listener called sleeps and has nothing to do (`Battle::audit` checks it).
            idle: bool,
        }
        impl Hooks {
            pub fn may_use_kit(&self, kit: &str, skills: &[&str]) -> bool {
                self.kits.as_ref().is_none_or(|keys| {
                    let listed = |name: &str| keys.binary_search(&kit_id(name)).is_ok();
                    listed(kit) || skills.iter().any(|&id| listed(id))
                })
            }

            pub fn remove_owner(&mut self, owner: usize) {
                $( self.$name.remove_owner(owner); )*
            }
        }
        impl Battle {
            pub fn hooks_mut(&mut self) -> &mut Hooks {
                &mut self.hooks
            }

            /// The actor that registered the active listener, including during nested dispatch.
            pub fn hook_owner(&self) -> Option<usize> {
                self.hooks.owner
            }

            pub fn stop_propagation(&mut self) {
                if self.hooks.depth > 0 {
                    self.hooks.stopped[self.hooks.depth - 1] = true;
                }
            }

            $($(#[$attr])* pub(super) fn $name(&mut self, $($arg: $ty),*) {
                events!(@emit self, $name $(, $arg)* $([ $source, $target ])?);
            })*
        }
    };
    (@prepare $b:ident, $name:ident, $source:expr, $target:expr) => {{
        let routes = &mut $b.hooks.$name.0;
        if routes.rows.len() < $b.actors.len() * routes.words {
            for i in routes.len()..$b.actors.len() {
                for word in 0..routes.words {
                    let row = routes.bind(&$b.actors[i], i, word);
                    routes.rows.push(row);
                }
            }
        }
        if !$b.buff_seq.may_skip()
            && let Some(error) = $b.hooks.$name.0.audit($b, stringify!($name), $source, $target)
        {
            $b.fault.get_or_insert(error);
        }
    }};
    (@emit $b:ident, $name:ident $(, $arg:ident)* [ $source:expr, $target:expr ]) => {{
        events!(@prepare $b, $name, $source, $target);
        if let Some(selection) = $b.hooks.$name.0.select($b, $source, $target) {
            selection.emit($b, stringify!($name), |battle, run| run(battle, $($arg),*));
        }
    }};
    (@emit $b:ident, $name:ident $(, $arg:ident)*) => {{
        let listeners = events!(@snapshot $b, $name $(, $arg)*);
        let frame = $b.hooks.depth;
        if frame == $b.hooks.stopped.len() {
            $b.fault.get_or_insert_with(|| format!("hook depth {}", stringify!($name)));
            return;
        }
        $b.hooks.stopped[frame] = false;
        $b.hooks.depth += 1;
        let previous_owner = $b.hooks.owner;
        for listener in listeners.iter() {
            let mut idle = false;
            if let Some(rest) = &listener.rest {
                idle = rest.asleep($b, $b.time());
                if idle && $b.buff_seq.may_skip() {
                    continue;
                }
                rest.seen.set(rest.watch.count(&$b.buff_seq));
            }
            if listener.handle.0.get() {
                continue;
            }
            $b.hooks.idle = idle;
            $b.hooks.owner = listener.owner;
            (listener.callback)($b, $($arg),*);
            if listener.once {
                listener.handle.remove();
            }
            if $b.hooks.stopped[frame] {
                break;
            }
        }
        $b.hooks.owner = previous_owner;
        $b.hooks.depth -= 1;
    }};
    (@snapshot $b:ident, on_skill_tick, $unit:ident, $skill:ident) => {{
        let Some(Some(event)) = $b.hooks.on_skill_tick.units.get($unit) else {
            return;
        };
        event.snapshot()
    }};
    (@snapshot $b:ident, $name:ident $(, $arg:ident)*) => {{
        let list = $b.hooks.$name.snapshot();
        if list.is_empty() { return; }
        list
    }};
    (@event ($callback:ty)) => { Event<$callback> };
    (@event ($callback:ty) $event:ty) => { $event };
}

#[path = "attack_events.rs"]
pub(super) mod attack_events;
pub use attack_events::StrikeProfile;

/// The modifier event distinguishes health restored, HP removed, and elemental gauge gain.
pub enum AppliedModifier<'a> {
    Damage {
        damage: &'a DamageEvent,
        hp_removed: f64,
    },
    Element {
        damage: &'a DamageEvent,
        gauge_added: f64,
    },
    Heal {
        options: HealOptions,
        hp_restored: f64,
    },
}

/// Outcome of a fatal hit after listeners run in priority order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fatal {
    Lethal,
    /// Hold at one HP. Remaining listeners can still run.
    Held,
    /// HP never came to zero, or a change of form took every buff off: nothing else answers.
    Averted,
}
impl Fatal {
    pub fn is_lethal(self) -> bool {
        self == Self::Lethal
    }
    pub fn hold(&mut self) {
        if self.is_lethal() {
            *self = Self::Held;
        }
    }
}

/// Resolve tied priorities in attachment order.
pub mod fatal_order {
    /// Ahead of the event: the damage itself stops short of zero.
    pub const DAMAGE: i32 = i32::MAX;
    pub const UNDEADABLE: i32 = i32::MAX - 1;
    pub const HIGHER: i32 = 2000;
    pub const TALENT: i32 = 0;
    pub const EQUIPMENT: i32 = -1;
    pub const SKILL: i32 = -2;
    pub const LOW: i32 = -1000;
    pub const LOWEST: i32 = -3000;
    pub const TITI_DOZE: i32 = -4000;
    pub const CLAMP_MINUS_HP: i32 = -5000;
}

/// Reserve shares of the original damage and settle them in order after all listeners return.
pub struct HpDamage {
    pub base: f64,
    pub amount: f64,
    pub transfers: Vec<HpTransfer>,
}
pub struct HpTransfer {
    pub amount: f64,
    pub tag: &'static str,
    pub apply: Box<dyn FnOnce(&mut Battle, f64, &[&'static str])>,
}

/// Identity and geometry visible after movement, before projectile arrivals are resolved.
pub struct ProjectileStep {
    pub id: u64,
    pub source: Option<usize>,
    pub target: Option<usize>,
    pub target_deployment: u32,
    pub x: f64,
    pub y: f64,
    pub target_x: f64,
    pub target_y: f64,
    pub speed: f64,
    pub age: f64,
    pub max_age: f64,
    /// Effects may change its speed, whether or not they may remove it.
    pub speed_changeable: bool,
    pub removable: bool,
    pub hit_dead: bool,
}

/// Callbacks held by their buff or projectile.
pub type BuffOnRemove = fn(&mut Battle, usize, &Buff);
pub type ProjectileOnHit = Rc<dyn Fn(&mut Battle, Option<usize>, f64, f64)>;
/// A straight projectile meeting a unit on its path: (battle, unit, x, y) -> end the projectile.
pub type ProjectileMeet = Rc<dyn Fn(&mut Battle, usize, f64, f64) -> bool>;

events! {
    pub on_ammo_used(unit:usize, left:u32, skill:&SkillContent),
    pub on_skill_ammo_cost(unit:usize, cost:&mut usize),
    pub on_bard_regen(unit:usize, target:usize, value:&mut f64),
    pub on_block_stand(blocker:usize, enemy:usize, to:&mut (f64,f64)),
    pub on_blocked(blocker:usize, enemy:usize) = BlockEvent,
    /// An operator let go of an enemy: neither lists the other any more.
    pub on_unblocked(blocker:usize, enemy:usize) = BlockEvent,
    pub on_damage_applied(target:usize, damage:&DamageEvent, amount:f64, hp_removed:f64) = DamageAppliedEvent [damage.source, target],
    pub on_damage_before_apply(target:usize, damage:&mut DamageEvent, amount:&mut f64) = DamageBeforeApplyEvent [damage.source, target],
    pub on_damage_landing(target:usize, damage:&DamageEvent, amount:f64) = DamageLandingEvent [damage.source, target],
    pub on_damage_output(target:usize, damage:&mut DamageEvent, amount:&mut f64) = DamageOutputEvent [damage.source, target],
    pub on_dodge(target:usize, damage:&DamageEvent),
    #[allow(dead_code)] pub on_element_hit(target:usize, damage:&mut DamageEvent),
    pub on_enemy_attack_start(enemy:usize, targets:&mut Vec<usize>),
    pub on_enemy_spawn(enemy:usize, at:(f64,f64)),
    pub on_palsy_trigger(enemy:usize, buff_seq:u64, keep:&mut bool),
    #[allow(dead_code)] pub on_hp_damage(target:usize, damage:&DamageEvent, settlement:&mut HpDamage) = HpDamageEvent [damage.source, target],
    /// Signed change before writing combat HP. Includes regeneration and skipped modifier events.
    pub on_hp_delta(target:usize, delta:&mut f64) = RecoveryEvent<HpCallback>,
    pub on_hp_removed(target:usize, removed:f64) = HpRemovedEvent [None, target],
    pub on_merchant_pay(unit:usize, cost:&mut f64, cancel:&mut bool),
    #[allow(dead_code)] pub on_modifier_applied(source:Option<usize>, credit:Option<usize>, target:usize, amount:f64, modifier:&AppliedModifier<'_>) = ModifierAppliedEvent [source, target],
    pub on_projectile_step(projectile:&mut ProjectileStep, cancel:&mut bool),
    pub on_boomerang_caught(unit:usize, flight:&ReturningAttack, point:(f64,f64)),
    pub on_boomerang_onward(unit:usize, flight:&ReturningAttack, target:Option<usize>, point:(f64,f64), handled:&mut bool),
    pub on_sp_gain(unit:usize, amount:&mut f64, source:SpSource, skill:&SkillContent),
    pub on_death_context(unit:usize, reason:DeathReason, killer:Option<usize>, dying:bool),
    /// A hand chess took over from an operator that left.
    pub on_bench_switch(left:usize, arrived:usize),
    pub on_bond_layer_gain(player:&str,bond:&str,source:Option<usize>,tile:Option<Tile>,reason:&str,amount:&mut f64),
    pub on_layer_gain(bond:&str, source:Option<usize>, reason:&str, amount:&mut f64),
    pub install_unit(unit:usize),
    pub on_roster_setup(),
    pub on_effect_setup(),
    pub on_battle_start(),
    pub on_battle_end(result:&mut Value),
    pub on_heal(source:Option<usize>, target:usize, amount:&mut f64, options:HealOptions) = RecoveryEvent<HealCallback>,
    pub on_attack_begin(source:usize),
    pub on_ability_start(unit:usize),
    pub on_attack_scale(source:usize, amount:&mut f64) = AttackScaleEvent [Some(source), source],
    pub on_skill_stopped(unit:usize),
    pub on_before_skill_cleanup(unit:usize),
    pub on_knockout(unit:usize),
    pub on_deploy(i:usize,initial:bool),
    /// The entrance is over. Follows on_deploy at once for a unit without one.
    pub on_located(i:usize,initial:bool),
    pub on_predefined_deployment_poll(seat:usize),
    pub on_before_attack(source:usize, targets:&mut Vec<usize>, is_skill:bool, profile:&mut StrikeProfile),
    pub on_select_attack_targets(source:usize, targets:&mut Vec<usize>),
    pub on_attack_end(source:usize),
    pub on_attack(source:usize, targets:&[usize], is_skill:bool, enemy:Option<(AttackCast, &[(usize, u32)])>) = AttackEvent,
    pub on_before_attack_launch(source:usize,targets:&mut Vec<usize>,splash:f64),
    pub on_kill_victim(killer:Option<usize>,victim:usize),
    pub on_damage_hit(target:usize, damage:&mut DamageEvent) = DamageHitEvent [damage.source, target],
    pub on_damage_calculate(target:usize, damage:&mut DamageEvent) = DamageCalculateEvent [damage.source, target],
    pub on_damage_taken(target:usize, damage:&DamageEvent, amount:f64) = DamageTakenEvent [damage.source, target],
    pub on_fatal(target:usize, damage:&DamageEvent, hp_amount:f64, outcome:&mut Fatal),
    /// The global buffs (equipment, bonds) of a unit were taken off it and put on again.
    pub on_global_buffs_renewed(unit:usize),
    pub on_element_burst(source:Option<usize>,credit:Option<usize>,target:usize,element:&str),
    /// Current time multiplier for a resistible effect. Only adjust scale, never the buff list.
    pub on_status_time_scale(target:usize, scale:&mut f64),
    pub on_before_status(source:Option<usize>,target:usize,event:&mut StatusEvent),
    pub on_status_applied(source:Option<usize>,target:usize,event:&StatusEvent,entered:bool),
    pub on_doll_swap(unit:usize,doll:bool),
    pub on_damaged(source:Option<usize>, target:usize, kind:DamageType, amount:f64, path:DamagePath, normal_or_splash:bool) = DamagedEvent [source, target],
    /// What the attack's ability puts on the target, before the damage of each of its strikes.
    pub on_attack_buffs(source:usize,target:usize,impact:UnitImpact),
    pub on_live_attack_landed(source:usize,point:(f64,f64),impact:UnitImpact),
    pub on_main_attack_hit(source:usize,target:usize,impact:UnitImpact),
    /// Every contact of an attack that strikes several times.
    pub on_strike_hit(source:usize,target:usize,impact:UnitImpact),
    pub on_attack_heal(source:usize,target:usize,is_skill:bool,amount:f64,first:bool),
    pub on_attack_hit(source:usize,target:usize,impact:UnitImpact),
    pub on_splash_attack_hit(source:usize,target:usize,impact:UnitImpact),
    pub on_kill(killer:usize),
    pub on_death(unit:usize),
    pub on_ally_death(unit:usize),
    pub on_enemy_death(unit:usize, killer:Option<usize>),
    pub on_before_skill_activate(unit:usize,skill:&SkillContent,cancel:&mut bool),
    pub on_skill_open(unit:usize,skill:&SkillContent),
    /// The skill's spell (Battle::skill_spell): at the cast, or at its attack event after the pre-delay.
    pub on_skill_spell(unit:usize,skill:&SkillContent),
    pub on_skill_start(unit:usize,skill:&SkillContent),
    pub on_skill_tick(unit:usize,skill:&SkillContent) = SkillTickEvent,
    pub on_skill_attack_performed(unit:usize, targets:&[usize]),
    pub on_skill_end(unit:usize,emits:bool),
    pub on_tick(now:f64) = TickEvent,
}

impl Hooks {
    /// Drop what `hold_aura` and `hold_block_aura` run for `owner`.
    pub(super) fn remove_auras(&mut self, owner: usize) {
        self.on_tick.remove_owner(owner);
        self.on_blocked.remove_owner(owner);
        self.on_unblocked.remove_owner(owner);
    }

    /// Sample the live HP ratio once per tick, independently of the events emitted by a hit or heal.
    pub fn on_hp_tick(&mut self, unit: usize, check: impl Fn(&mut Battle, usize, f64) + 'static) {
        self.on_tick.on_owned(unit, 0, false, move |battle, _| {
            let actor = &battle.actors()[unit];
            if actor.alive && !actor.hidden && actor.hp() > 0. {
                let ratio = actor.hp_ratio();
                check(battle, unit, ratio);
            }
        });
    }

    pub(super) fn build(
        install_units: fn(&mut Self),
        install_effects: fn(&mut Self),
        kits: Option<Vec<u64>>,
    ) -> Self {
        let mut h = Self::default();
        // A move deployment refreshes the terrain effect without resetting contact.
        h.on_deploy.on(90, false, |battle, unit, _| {
            if battle.actors[unit].is_move_deployment() {
                let now = battle.time();
                battle.stage_rules.refresh(&mut battle.actors[unit], now);
            }
        });
        unit_runtime::install(&mut h);
        super::doll::install(&mut h);
        install_effects(&mut h);
        h.on_tick.when(None, 0, Watch::ANYONE, |b, _| b.tick_stacking_speed());
        wave_runtime::install(&mut h);
        effect_runtime::install(&mut h);
        h.kits = kits;
        install_units(&mut h);
        h.kits = None;
        h
    }
}

/// Register in authored order, before the first deployment. A future reinforcement
/// can already be listening while it is still on a bench or in a player's hand.
pub(super) fn field_kits(field: &FieldRows) -> Vec<u64> {
    // The rows include command reserves in units, for every player.
    let pieces = field.units.iter().chain(&field.bench).flatten();
    let pieces = pieces.flat_map(|row| &row.kits);
    let mut kits: Vec<_> = pieces.chain(field.effect_kits.iter()).copied().collect();
    kits.sort_unstable();
    kits
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kit_selection_covers_future_entries_and_skill_aliases() {
        let field = FieldRows::from_value(&json!({"unit":{
            "units":[[{"definition":{"kitKey":"board","charId":"alias"}}],
                     [{"definition":{"skill":{"id":"shared"}}}]],
            "bench":[[],[{"definition":{"kitKey":"reserve"}}]]
        },"effect":{
            "mapUnits":{"m":{"id":"map"}},
            "synergies":{"later":{"summon":{"id":"summon"}}}
        }}))
        .unwrap();
        let mut hooks = Hooks::default();
        assert!(hooks.may_use_kit("unlisted", &[]));
        hooks.kits = Some(field_kits(&field));
        for key in ["board", "alias", "reserve", "map", "summon"] {
            assert!(hooks.may_use_kit(key, &[]), "{key}");
        }
        assert!(hooks.may_use_kit("unlisted", &["other", "shared"]));
        assert!(!hooks.may_use_kit("unlisted", &["other"]));
    }

    #[test]
    fn ordered_snapshots_ignore_late_additions_and_removed_handlers() {
        let mut e = Event::default();
        let removed = e.on(0, false, 1);
        e.on(10, false, 2);
        e.on(10, true, 3);
        e.on_owned(42, 1, false, 5);
        let snapshot = e.0.clone();
        e.remove_owner(42);
        e.on(20, false, 4);
        removed.remove();
        let live = |v: &Vec<Listener<i32>>| {
            v.iter()
                .filter(|s| !s.handle.0.get())
                .map(|s| s.callback)
                .collect::<Vec<_>>()
        };
        assert_eq!(live(&snapshot), [2, 3]);
        assert_eq!(live(&e.0), [4, 2, 3]);
    }
}

impl Battle {
    pub(super) fn install_actor_hooks(&mut self, unit: usize) {
        self.install_held_talents(unit);
        self.install_nearby_death_heal(unit);
        if let Some(install) = self.actors[unit]
            .op
            .as_ref()
            .and_then(|op| op.install_owned_hooks)
        {
            install(self, unit);
        }
    }

    pub fn notify_doll_swap(&mut self, unit: usize, doll: bool) {
        self.on_doll_swap(unit, doll);
    }
    pub fn notify_element_burst(
        &mut self,
        source: Option<usize>,
        credit: Option<usize>,
        target: usize,
        element: &str,
    ) {
        self.on_element_burst(source, credit, target, element);
    }
    /// Listeners may scale one ally's share of the bard's regeneration.
    pub fn notify_bard_regen(&mut self, unit: usize, target: usize, value: &mut f64) {
        self.on_bard_regen(unit, target, value);
    }
    /// For a status held as a buff with its own key: its content emits the status event itself.
    pub fn notify_status_applied(
        &mut self,
        source: Option<usize>,
        target: usize,
        event: &StatusEvent,
        entered: bool,
    ) {
        self.on_status_applied(source, target, event, entered);
    }
    pub fn notify_gauge_damage(&mut self, target: usize, damage: &DamageEvent, amount: f64) {
        self.on_damage_taken(target, damage, amount);
    }
}
