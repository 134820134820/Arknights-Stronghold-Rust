use super::*;
use std::{any::TypeId, cell::Cell, collections::HashMap};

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
}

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
            },
        );
        handle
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

capturing_event!(DamageTakenEvent(usize, &DamageEvent, f64));
capturing_event!(DamageHitEvent(usize, &mut DamageEvent));
capturing_event!(AttackEvent(usize, &[usize], bool, Option<&[(usize, u32)]>));
capturing_event!(TickEvent(f64));

type SkillTickFn = fn(&mut Battle, usize, &SkillContent);

#[derive(Clone, Copy)]
struct SkillTickHandler {
    kit: Option<TypeId>,
    run: SkillTickFn,
}

#[derive(Default)]
pub struct SkillTickEvent {
    all: Event<SkillTickHandler>,
    by_kit: HashMap<Option<TypeId>, Rc<Vec<Listener<SkillTickHandler>>>>,
}

impl SkillTickEvent {
    pub fn on(&mut self, priority: i32, once: bool, run: SkillTickFn) -> Subscription {
        self.by_kit.clear();
        self.all
            .on(priority, once, SkillTickHandler { kit: None, run })
    }

    pub fn on_owned(
        &mut self,
        owner: usize,
        priority: i32,
        once: bool,
        run: SkillTickFn,
    ) -> Subscription {
        self.by_kit.clear();
        self.all
            .on_owned(owner, priority, once, SkillTickHandler { kit: None, run })
    }

    /// A permanent priority-zero listener which only acts on the skill owner's fixed kit type.
    pub fn on_kit<T: 'static>(&mut self, run: SkillTickFn) {
        self.by_kit.clear();
        self.all.on(
            0,
            false,
            SkillTickHandler {
                kit: Some(TypeId::of::<T>()),
                run,
            },
        );
    }

    fn remove_owner(&mut self, owner: usize) {
        let previous = self.all.0.len();
        self.all.remove_owner(owner);
        // remove_owner only deletes listeners. Equal lengths leave every cached list valid.
        if self.all.0.len() != previous {
            self.by_kit.clear();
        }
    }

    fn snapshot(&self) -> Rc<Vec<Listener<SkillTickHandler>>> {
        self.all.snapshot()
    }

    fn matching(&mut self, kit: Option<TypeId>) -> Rc<Vec<Listener<SkillTickHandler>>> {
        // Preserve the current event's ordering and share each live removal handle with nested emissions.
        Rc::clone(self.by_kit.entry(kit).or_insert_with(|| {
            Rc::new(
                self.all
                    .0
                    .iter()
                    .filter(|l| l.callback.kit.is_none() || l.callback.kit == kit)
                    .cloned()
                    .collect(),
            )
        }))
    }
}

// Rc snapshots permit a nested hit to re-enter the same event. Registration never changes the
// current dispatch; removing a subscription skips its remaining calls, including in the snapshot.
macro_rules! events {
    ($( $(#[$attr:meta])* $vis:vis $name:ident($($arg:ident : $ty:ty),*) $(= $event:ty)? ),* $(,)?) => {
        #[derive(Default)]
        pub struct Hooks {
            $($vis $name: events!(@event (fn(&mut Battle,$($ty),*)) $($event)?),)*
            depth: usize,
            owner: Option<usize>,
            stopped: [bool; 32],
        }
        impl Hooks {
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
                let listeners = self.hooks.$name.snapshot();
                if listeners.is_empty() {
                    return;
                }
                let frame = self.hooks.depth;
                if frame == self.hooks.stopped.len() {
                    self.fault.get_or_insert_with(|| format!("hook depth {}", stringify!($name)));
                    return;
                }
                let listeners = events!(@select $name, self, listeners $(, $arg)*);
                self.hooks.stopped[frame] = false;
                self.hooks.depth += 1;
                let previous_owner = self.hooks.owner;
                for listener in listeners.iter() {
                    if listener.handle.0.get() {
                        continue;
                    }
                    self.hooks.owner = listener.owner;
                    (events!(@callback $name, listener))(self, $($arg),*);
                    if listener.once {
                        listener.handle.remove();
                    }
                    if self.hooks.stopped[frame] {
                        break;
                    }
                }
                self.hooks.owner = previous_owner;
                self.hooks.depth -= 1;
            })*
        }
    };
    (@select on_skill_tick, $b:ident, $all:ident, $unit:ident, $skill:ident) => {
        $b.hooks.on_skill_tick.matching($b.actors[$unit].op.as_ref()
            .and_then(|u| u.kit_config.as_deref()).map(Any::type_id))
    };
    (@select $name:ident, $b:ident, $all:ident $(, $arg:ident)*) => { $all };
    (@callback on_skill_tick, $listener:ident) => { $listener.callback.run };
    (@callback $name:ident, $listener:ident) => { $listener.callback };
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
    /// A native visible bolt allows speed changes independently of removability.
    pub speed_changeable: bool,
    pub removable: bool,
    pub hit_dead: bool,
}

/// Object-local callbacks belong to their buff/projectile rather than the global event bus.
pub type BuffOnRemove = fn(&mut Battle, usize, &Buff);
pub type ProjectileOnHit = Rc<dyn Fn(&mut Battle, Option<usize>, f64, f64)>;
/// A straight projectile meeting a unit on its path: (battle, unit, x, y) -> end the projectile.
pub type ProjectileMeet = Rc<dyn Fn(&mut Battle, usize, f64, f64) -> bool>;

events! {
    // Port-first declarations. The owning package wires dispatch with its first content consumer.
    // A dormant declaration does not make the event an implemented interface.
    pub on_ammo_used(unit:usize, left:u32, skill:&SkillContent),
    pub on_skill_ammo_cost(unit:usize, cost:&mut usize),
    pub on_bard_regen(unit:usize, target:usize, value:&mut f64),
    pub on_blocked(blocker:usize, enemy:usize),
    pub on_damage_applied(target:usize, damage:&DamageEvent, amount:f64, hp_removed:f64),
    pub on_damage_before_apply(target:usize, damage:&mut DamageEvent, amount:&mut f64),
    pub on_damage_landing(target:usize, damage:&DamageEvent, amount:f64),
    pub on_damage_output(target:usize, damage:&mut DamageEvent, amount:&mut f64),
    pub on_dodge(target:usize, damage:&DamageEvent, cancelled:bool),
    #[allow(dead_code)] pub on_element_hit(target:usize, damage:&mut DamageEvent),
    pub on_enemy_attack_start(enemy:usize, targets:&mut Vec<usize>),
    pub on_enemy_spawn(enemy:usize, at:(f64,f64)),
    pub on_palsy_trigger(enemy:usize, buff_seq:u64, keep:&mut bool),
    #[allow(dead_code)] pub on_hp_damage(target:usize, damage:&DamageEvent, settlement:&mut HpDamage),
    pub on_merchant_pay(unit:usize, cost:&mut f64, cancel:&mut bool),
    #[allow(dead_code)] pub on_modifier_applied(source:Option<usize>, credit:Option<usize>, target:usize, amount:f64, modifier:&AppliedModifier<'_>),
    pub on_projectile_step(projectile:&mut ProjectileStep, cancel:&mut bool),
    pub on_boomerang_caught(unit:usize, flight:&ReturningAttack, point:(f64,f64)),
    pub on_boomerang_onward(unit:usize, flight:&ReturningAttack, target:Option<usize>, point:(f64,f64), handled:&mut bool),
    pub on_sp_gain(unit:usize, amount:&mut f64, source:SpSource, skill:&SkillContent),
    pub on_death_context(unit:usize, reason:DeathReason, killer:Option<usize>, dying:bool),
    pub on_bond_layer_gain(player:&str,bond:&str,source:Option<usize>,tile:Option<Tile>,reason:&str,amount:&mut f64),
    pub on_layer_gain(bond:&str, source:Option<usize>, reason:&str, amount:&mut f64),
    pub install_unit(unit:usize),
    pub on_roster_setup(),
    pub on_effect_setup(),
    pub on_battle_start(),
    pub on_battle_end(result:&mut Value),
    pub on_heal(source:Option<usize>, target:usize, amount:&mut f64, options:HealOptions),
    pub on_attack_begin(source:usize),
    pub on_attack_scale(source:usize, amount:&mut f64),
    pub on_skill_stopped(unit:usize),
    pub on_before_skill_cleanup(unit:usize),
    pub on_knockout(unit:usize),
    pub on_deploy(i:usize,initial:bool),
    pub on_before_attack(source:usize, targets:&mut Vec<usize>, is_skill:bool, profile:&mut StrikeProfile),
    pub on_select_attack_targets(source:usize, targets:&mut Vec<usize>),
    pub on_attack_end(source:usize),
    pub on_attack(source:usize, targets:&[usize], is_skill:bool, target_deployments:Option<&[(usize, u32)]>) = AttackEvent,
    pub on_before_attack_launch(source:usize,targets:&mut Vec<usize>,splash:f64),
    pub on_kill_victim(killer:Option<usize>,victim:usize),
    pub on_damage_hit(target:usize, damage:&mut DamageEvent) = DamageHitEvent,
    pub on_damage_calculate(target:usize, damage:&mut DamageEvent),
    pub on_damage_taken(target:usize, damage:&DamageEvent, amount:f64) = DamageTakenEvent,
    pub on_fatal(target:usize, damage:&DamageEvent, hp_amount:f64, prevented:&mut bool),
    pub on_element_burst(source:Option<usize>,credit:Option<usize>,target:usize,element:&str),
    pub on_before_status(source:Option<usize>,target:usize,event:&mut StatusEvent),
    pub on_status_applied(source:Option<usize>,target:usize,event:&StatusEvent,entered:bool),
    pub on_doll_swap(unit:usize,doll:bool),
    pub on_hit(source:Option<usize>, target:usize, kind:DamageType, amount:f64, path:Option<AttackPath>, normal_or_splash:bool),
    pub on_damaged(source:Option<usize>, target:usize, kind:DamageType, amount:f64, path:Option<AttackPath>, normal_or_splash:bool),
    pub on_attack_landed(source:usize,point:(f64,f64),impact:UnitImpact),
    pub on_main_attack_hit(source:usize,target:usize,impact:UnitImpact),
    pub on_attack_heal(source:usize,target:usize,is_skill:bool,amount:f64,first:bool),
    pub on_attack_hit(source:usize,target:usize,impact:UnitImpact),
    pub on_splash_attack_hit(source:usize,target:usize,impact:UnitImpact),
    pub on_kill(killer:usize),
    pub(super) after_injury(origin:effect_runtime::DamageOrigin,target:usize,damage:f64),
    pub on_death(unit:usize),
    pub on_ally_death(unit:usize),
    pub on_enemy_death(unit:usize, killer:Option<usize>),
    pub on_before_skill_activate(unit:usize,skill:&SkillContent,cancel:&mut bool),
    pub on_skill_open(unit:usize,skill:&SkillContent),
    pub on_skill_start(unit:usize,skill:&SkillContent),
    pub on_skill_tick(unit:usize,skill:&SkillContent) = SkillTickEvent,
    pub on_skill_attack_performed(unit:usize, targets:&[usize]),
    pub on_skill_end(unit:usize,emits:bool),
    pub on_tick(now:f64) = TickEvent,
}

impl Hooks {
    pub(super) fn build(install_units: fn(&mut Self), install_effects: fn(&mut Self)) -> Self {
        let mut h = Self::default();
        h.on_deploy.on(90, false, |battle, unit, _| {
            if battle.actors[unit].is_move_deployment() {
                let now = battle.time();
                battle.stage_rules.refresh(&mut battle.actors[unit], now);
            }
        });
        unit_runtime::install(&mut h);
        super::doll::install(&mut h);
        install_effects(&mut h);
        h.on_tick.on(0, false, |b, _| {
            b.tick_stacking_speed();
        });
        wave_runtime::install(&mut h);
        effect_runtime::install(&mut h);
        install_units(&mut h);
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skill_tick_snapshots_preserve_order_and_live_handles() {
        let mut event = SkillTickEvent::default();
        let noop: SkillTickFn = |_, _, _| {};
        let global = event.on(0, false, noop);
        event.on_kit::<u8>(noop);
        event.on_kit::<u16>(noop);
        event.on_owned(4, 0, true, noop);
        let kit = Some(TypeId::of::<u8>());
        let live = |list: &[Listener<SkillTickHandler>]| {
            list.iter()
                .filter(|l| !l.handle.0.get())
                .map(|l| (l.owner, l.callback.kit, l.once))
                .collect::<Vec<_>>()
        };
        let old = event.matching(kit);
        assert_eq!(
            live(&old),
            [
                (None, None, false),
                (None, kit, false),
                (Some(4), None, true)
            ]
        );
        assert_eq!(live(&event.matching(None)).len(), 2);
        event.on_owned(7, 1, false, noop);
        global.remove();
        event.remove_owner(4);
        assert_eq!(live(&old), [(None, kit, false)]);
        assert_eq!(
            live(&event.matching(kit)),
            [(Some(7), None, false), (None, kit, false)]
        );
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
    pub fn notify_bard_regen(&mut self, unit: usize, target: usize, value: &mut f64) {
        self.on_bard_regen(unit, target, value);
    }
    /// A content-held status (a buff with its own key and a JS `status`) emits `statusApplied` itself.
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
        self.defensive_status(damage.source, damage.credit, target, amount, false);
    }
}
