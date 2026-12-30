use simcore_model::wave_content::FollowTiming;
use super::*;
use hooks::StrikeProfile;
use simcore_model::combat::Throw;
use simcore_model::heal_flight::HealFlight;
use simcore_model::replacement_skill::Register;
use simcore_model::wave_content::{Retarget, ShotWait};
use std::cell::Cell;

pub(super) type ShotAction = Box<dyn FnOnce(&mut Battle, Landing)>;

enum Contact {
    Whole(Option<ShotAction>),
    Opening,
    Later { last: bool },
}

enum SpellTargets {
    Locked(Vec<(usize, u32)>),
    Select(Retarget, Option<(usize, u32)>),
}

#[derive(Clone, Copy, Debug)]
pub struct Payload {
    owner: Deployment,
    pub(super) atk: f64,
}

impl Battle {
    pub fn payload(&self, i: usize) -> Payload {
        Payload { owner: self.deployed_ref(i), atk: self.actors[i].attack() }
    }
}

impl Payload {
    pub fn fly_from(
        self, b: &mut Battle, from: (f64, f64), target: impl Into<EnemyShotTarget>, speed: f64, hit_dead: bool,
        on_hit: impl Fn(&mut Battle, Option<usize>, f64, f64) + 'static,
    ) -> u64 {
        b.projectile_from(self.owner.0, from, target, speed, hit_dead, on_hit)
    }

    pub fn source(self, b: &Battle) -> Option<usize> { self.owner.live(b) }

    pub fn attack(self, b: &Battle) -> f64 {
        self.source(b).map_or(self.atk, |i| b.actors[i].attack())
    }

    pub fn hit(self, b: &Battle, kind: DamageType, amount: f64, path: DamagePath, ty: AttackType) -> DamageEvent {
        let mut hit = DamageEvent::classified(self.source(b), kind, amount, path, ty);
        hit.credit = Some(self.owner.0);
        hit
    }

    pub fn status(self, b: &mut Battle, j: usize, status: Status, span: f64) {
        b.apply_status(self.source(b), j, StatusEvent::new(status, span));
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Landing {
    pub point: (f64, f64),
    pub(super) impact: UnitImpact,
}

impl UnitImpact {
    fn payload(self) -> Payload {
        let cast = self.attack();
        Payload {
            owner: Deployment(cast.source, cast.deployment),
            atk: self.launch.map_or(0., |l| l.atk),
        }
    }
}

impl Landing {
    pub fn attack(self) -> AttackCast { self.impact.attack() }
    pub fn payload(self) -> Payload { self.impact.payload() }
    pub fn source(self, b: &Battle) -> Option<usize> { self.payload().source(b) }

    pub fn config<T: std::any::Any>(self, b: &Battle) -> Option<&T> {
        b.actors[self.impact.attack().source].unit_config()
    }

    pub fn main_target(self) -> Option<usize> { self.impact.main_target() }
    pub fn is_skill(self) -> bool { self.impact.is_skill() }
    pub fn is_ranged(self) -> bool { self.impact.is_ranged() }
    pub fn attack_scale(self) -> f64 { self.impact.attack_scale() }

    pub(super) fn hit(self, b: &Battle, kind: DamageType, amount: f64, path: DamagePath, ty: AttackType) -> DamageEvent {
        let mut hit = self.payload().hit(b, kind, amount, path, ty);
        hit.is_skill = self.is_skill();
        hit
    }

    pub fn damage(self, b: &Battle, kind: DamageType, scale: f64, path: DamagePath, ty: AttackType) -> DamageEvent {
        let atk = b.shot_atk(self.impact.attack().source, self.impact);
        self.hit(b, kind, atk * scale, path, ty)
    }

    pub fn strike(self, b: &Battle, kind: DamageType, scale: f64, path: DamagePath, ty: AttackType) -> DamageEvent {
        self.impact.attack().bind(self.damage(b, kind, scale, path, ty))
    }

    pub fn status(self, b: &mut Battle, j: usize, status: Status, span: f64) {
        self.payload().status(b, j, status, span);
    }
}

impl Battle {
    fn on_attack_landed(&mut self, i: usize, point: (f64, f64), impact: UnitImpact) {
        let contact = Landing { point, impact };
        if let Some(land) = self.actors[i].op.as_ref().and_then(|op| op.on_landing) {
            land(self, contact);
        } else if let Some(land) = self.actors[i].wave.on_landing
            && let Some(enemy) = self.actors[i].enemy.clone()
            && let Some(ability) = &enemy.ability
        {
            land(self, contact, enemy.dmg_type, ability);
        }
        if contact.source(self).is_some() {
            self.on_live_attack_landed(i, point, impact);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct FlyingAttack {
    pub(super) kind: DamageType,
    scale: f64,
    hits: usize,
    impact: UnitImpact,
}

impl FlyingAttack {
    fn record_launch(&mut self, b: &Battle, i: usize) {
        let a = &b.actors[i];
        self.impact.path = AttackPath::Ranged;
        self.impact.launch = Some(unit_runtime::Launch {
            atk: a.s.atk,
            shock_gap: b.shock_gap(i),
            fixed: self.impact.is_skill() && a.skill_definition().is_some_and(|k| k.attack.cached_atk),
        });
    }

    fn hit(
        self, battle: &mut Battle, source: usize, target: Option<usize>, (x, y): (f64, f64),
        on_hit: Option<ShotAction>,
    ) {
        if let Some(splash) = battle.actors[source].wave.splash
            && let Some(enemy) = battle.actors[source].enemy.clone()
            && let Some(ability) = &enemy.ability
        {
            let mut impact = self.impact;
            impact.attack_scale = self.scale;
            impact.main_target = target;
            splash(battle, Landing { point: (x, y), impact }, self.kind, ability);
        }
        let gone = battle.launcher_gone(source, self.impact);
        if let Some(j) = target && !gone {
            battle.strike(source, j, self.kind, self.scale, self.hits, self.impact, Contact::Whole(on_hit));
            return;
        }
        if let Some(action) = on_hit {
            let mut impact = self.impact;
            impact.attack_scale = self.scale;
            impact.main_target = target;
            action(battle, Landing { point: (x, y), impact });
        }
        if gone {
            self.hit_alone(battle, source, target, (x, y));
            return;
        }
        let mut impact = self.impact;
        battle.read_splash_radius(source, &mut impact);
        if impact.splash > 0. {
            battle.on_attack_begin(source);
            let actor = &battle.actors[source];
            let scale = self.scale * actor.mul(Attr::AtkScaleMul);
            let amount = battle.shot_atk(source, impact) * scale;
            battle.splash(source, None, (x, y), impact, self.kind, amount);
            battle.schedule_aftershocks(source, (x, y), impact);
        }
        // An arriving shot still triggers its landing effects when it has lost its target.
        impact.attack_scale = self.scale;
        battle.on_attack_landed(source, (x, y), impact);
    }

    /// A projectile whose owner left uses its launch ATK without the owner’s talents.
    fn hit_alone(self, battle: &mut Battle, source: usize, target: Option<usize>, point: (f64, f64)) {
        let mut impact = self.impact;
        impact.attack_scale = self.scale;
        impact.main_target = target;
        let amount = battle.shot_atk(source, impact) * self.scale;
        if let Some(j) = target {
            let ranged = battle.actors[source].op.as_ref().is_some_and(|c| c.profile.ranged_scale.is_some());
            let scale = if ranged { battle.unit_attack_scale(source, j, impact) } else { 1. };
            for _ in 0..self.hits {
                if !battle.actors[j].alive {
                    break;
                }
                let damage = Landing { point, impact }.strike(
                    battle, self.kind, self.scale * scale, DamagePath::Ranged, AttackType::Normal,
                );
                battle.deal_damage(j, damage);
            }
        }
        if impact.splash > 0. {
            battle.splash(source, target, point, impact, self.kind, amount);
        }
        battle.schedule_aftershocks(source, point, impact);
        battle.on_attack_landed(source, point, impact);
    }
}

/// The originating attack and deployment are carried across every leg of a boomerang.
#[derive(Clone)]
pub struct ReturningAttack {
    damage: FlyingAttack,
    sent_back: Rc<Cell<bool>>,
}

impl ReturningAttack {
    pub fn is_skill(&self) -> bool {
        self.damage.impact.is_skill()
    }

    pub fn attack(&self) -> AttackCast {
        self.damage.impact.attack()
    }

    pub fn payload(&self) -> Payload { self.damage.impact.payload() }

    pub fn home(&self, battle: &Battle) -> bool {
        self.payload().source(battle).is_some()
    }

    pub fn hit(&self, battle: &mut Battle, target: usize, point: (f64, f64)) {
        self.damage.hit(battle, self.attack().source, Some(target), point, None);
    }

    pub fn come_back(&self, battle: &mut Battle, point: (f64, f64)) {
        self.start_return(battle, point, None);
    }

    pub fn return_through(
        &self, battle: &mut Battle, point: (f64, f64), radius: f64,
        hit: impl Fn(&mut Battle, usize) + 'static,
    ) {
        self.start_return(battle, point, Some(Sweep {
            radius,
            hit: Vec::new(),
            on_meet: Rc::new(move |b, j, _, _| { hit(b, j); false }),
        }));
    }

    fn start_return(&self, b: &mut Battle, point: (f64, f64), mut sweep: Option<Sweep>) {
        let Some(source) = self.payload().source(b) else { return };
        if self.sent_back.replace(true) { return }
        let flight = self.clone();
        if let Some(sweep) = &mut sweep {
            sweep.foes(b, point);
            if !self.home(b) { return }
        }
        self.payload().fly_from(b, point, source, 3.75, true, move |b, _, x, y| {
            if flight.home(b) {
                let out = &mut b.actors[source].boomerangs_out.1;
                if *out > 0 {
                    *out -= 1;
                    b.on_boomerang_caught(source, &flight, (x, y));
                }
            }
        });
        if let ShotImpact::Skill { sweep: slot, .. } = &mut b.shots.last_mut().unwrap().impact {
            *slot = sweep;
        }
    }
}

impl Sweep {
    fn meet(&mut self, b: &mut Battle, j: usize, (x, y): (f64, f64)) -> bool {
        if self.hit.contains(&j) || !b.actors[j].alive { return false }
        self.hit.push(j);
        (self.on_meet)(b, j, x, y)
    }

    fn foes(&mut self, b: &mut Battle, point: (f64, f64)) -> bool {
        use super::targeting::Aim;
        let aim = Aim { can_hit_fly: true, ..Aim::default() };
        b.collider_targets(point, self.radius, aim).into_iter().any(|j| self.meet(b, j, point))
    }
}

impl Shot {
    fn view(&self) -> hooks::ProjectileStep {
        hooks::ProjectileStep {
            id: self.id(),
            source: self.source,
            target: self.target,
            target_deployment: self.seq,
            x: self.x,
            y: self.y,
            target_x: self.tx,
            target_y: self.ty,
            speed: self.speed,
            age: self.age,
            max_age: self.max_age,
            speed_changeable: true,
            removable: self.removable,
            hit_dead: self.hit_dead,
        }
    }

    pub(super) fn id(&self) -> u64 {
        match self.impact {
            ShotImpact::Attack { id, .. } | ShotImpact::Skill { id, .. } => id,
        }
    }
}

/// One heal of an attack, as it leaves the healer.
#[derive(Clone, Copy, Debug)]
struct HealShot {
    /// ATK multiplier (the attack scale times the heal scale).
    scale: f64,
    element_ratio: f64,
    is_skill: bool,
    first: bool,
    /// SP the healed target gains (the live skill's heal_hit_sp).
    sp: Option<f64>,
    /// A recovery cast: (camouflage and heal-over-time seconds, heal-over-time ATK scale).
    recovery: Option<(f64, f64)>,
    /// The healer's deployment and ATK at launch.
    launch: (u32, f64),
}

/// Which of its clips a unit's attack plays.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AttackKind {
    Normal,
    /// On an enemy it blocks, where the default mode strikes those another way.
    Melee,
    /// On an ally, where the skill also attacks enemies.
    Heal,
    /// The action on the unit itself.
    Owner,
    /// The attack that strikes twice, where a talent decides it as the attack starts.
    Double,
}

impl Actor {
    // A delayed switch leaves the previous attack attached until the
    // self buff lands. A shot during that gap cannot spend skill ammo.
    pub(crate) fn uses_skill_attack(&self, k: &SkillContent) -> bool {
        self.active
            && !(self.spell_pending && simcore_model::skill_cast_state::mode_on_spell(&k.id))
    }

    /// Stand through at least the next `turns` movement turns, this tick's own when it has yet to come. An
    /// enemy does not move while it casts a skill, nor on the frame it picks the skill or the frame it goes
    /// back to moving. Route waits run on meanwhile, and a stun or a displacement ends the hold.
    pub fn hold_turns(&mut self, turns: u32) {
        if turns > self.held_turns {
            self.held_through_stun = false;
        }
        self.held_turns = self.held_turns.max(turns);
    }
    /// What is left of the main attack's cooldown as the attack begins: outside the timed cycle its wind-up runs in the
    /// cooldown's last seconds.
    pub(crate) fn attack_lead(&self) -> f64 {
        if self.attack_cycle() {
            0.
        } else {
            self.attack_swing().map_or(0., |(wind, _)| wind)
        }
    }
    /// Restart the main attack's cooldown now: a full interval with `wait_first`, otherwise ready at once.
    /// Some enemy skills do this when their cast ends.
    pub fn restart_attack(&mut self, wait_first: bool) {
        if self.enemy.is_none() {
            return;
        }
        if self.attack_cycle() {
            self.cd.period = self.interval();
            self.wait_for_attack(if wait_first { self.cd.period } else { 0. });
            return;
        }
        let wind = self.attack_lead();
        self.wait_for_attack(if wait_first { self.attack_period() + wind } else { wind });
    }
    /// The basic attack, or a skill picked in its place, can begin on the enemy's coming turn. The clock is the one
    /// `enemy_attack_step` is about to advance.
    pub fn attack_due(&self, now: f64) -> bool {
        if !self.attack_cycle() {
            let (wind, dt) = (self.attack_lead(), self.dt());
            let cd = self.attack_cooldown();
            return cd <= 1e-9 || (cd > wind + 1e-9 && cd - dt <= wind + 1e-9);
        }
        if self.swinging || !self.left_attack(now) {
            return false;
        }
        let left = self.cd.wait.left(self.attack_turn + 1, self.dt());
        self.cooldown_elapsed()
            || self.cast_ends(now)
                && !self.swing_free
                && (left <= 0. || left < HALF_FRAME && self.cast_timed && (self.cast_seconds - self.interval()).abs() < 1e-6)
    }
    /// An attack's cast is under way, or an action cast in its place.
    fn attack_casting(&self) -> bool {
        self.cast_timed || self.cast_open.is_some()
    }
    /// The enemy's cast under way is over at `now`.
    fn cast_ends(&self, now: f64) -> bool {
        self.attack_state_until.is_finite() && now >= self.attack_state_until - 1e-9
            && now < self.attack_state_until + self.dt() - 1e-9
    }
    /// The enemy is past its last attack and can look for the next: a blocked one, or a device, on the frame the cast
    /// ends, one freed during the cast a frame later, one that nobody blocked as it began two frames later.
    fn left_attack(&self, now: f64) -> bool {
        let wait = if self.swing_free {
            2.
        } else if self.blocker.is_some() || self.fixed_device {
            0.
        } else {
            1.
        };
        now >= self.attack_state_until + wait * self.dt() - 1e-9
    }
    /// The enemy's attack is cut short at `now`, by a stun or a lost target.
    pub(super) fn cut_attack(&mut self, now: f64) {
        self.end_cast_cooldown();
        self.attack_state_until = self.attack_state_until.min(now);
    }
    /// The rate left by 迟钝 (the "slowdown" buff). It slows attack speed, movement and animation by the same
    /// factor; only the strongest holder counts. Kept within 0.03..4, the bounds of the animation rate. The
    /// strength is the value the holder keeps, whatever its source writes into its stat modifiers.
    pub fn slow_down(&self) -> f64 {
        self.attrs.slow_down.clamp(0.03, 4.)
    }

    /// A feared enemy flees when it has no attack target.
    fn enemy_attack_disabled(&self) -> bool {
        self.flag(Flag::Disarm)
    }

    /// 战栗 prevents a blocked enemy’s basic attacks. Skills remain available.
    fn combat_barred(&self) -> bool {
        self.blocker.is_some() && self.flag(Flag::Tremble)
    }

    /// Interrupt the enemy's basic attack under way: its strike does not come. As with a stun, the cooldown
    /// keeps its progress.
    pub fn interrupt_swing(&mut self) {
        self.swinging = false;
        self.swing = SwingTargets::default();
        self.cut_attack(f64::NEG_INFINITY);
        self.palsy_deadline = f64::INFINITY;
    }
    /// Stand through exactly the next `turns` movement turns, ending a longer hold.
    pub fn set_held_turns(&mut self, turns: u32) {
        self.held_turns = turns;
        self.held_through_stun = false;
    }
    /// set_held_turns for a cast that a stun does not interrupt: a stun meanwhile leaves the hold running.
    pub fn set_held_turns_through_stun(&mut self, turns: u32) {
        self.held_turns = turns;
        self.held_through_stun = true;
    }
    pub fn set_attack_timing(&mut self, cooldown: f64, stand_until: Option<f64>) {
        self.set_kit_cooldown(cooldown);
        if let Some(until) = stand_until {
            self.stand = self.stand.max(until);
        }
    }
}

/// Whether an enemy's attack takes its targets as it begins (0) or only at the strike.
fn selects_at_strike(timing: Option<&simcore_model::wave_content::AttackTiming>) -> bool {
    timing.is_some_and(|t| t.select != 0)
}

fn keep_input(targets: &mut Vec<usize>, input: Option<usize>) {
    if let Some(j) = input.filter(|j| !targets.contains(j)) {
        targets.pop();
        targets.push(j);
    }
}

impl Battle {
    /// Visit the current flights in dispatch order. Write speed and max_age or return false to remove the shot.
    pub fn edit_projectiles(&mut self, mut edit: impl FnMut(&mut hooks::ProjectileStep) -> bool) {
        self.shots.retain_mut(|shot| {
            let mut view = shot.view();
            if !edit(&mut view) {
                return false;
            }
            shot.speed = view.speed;
            shot.max_age = view.max_age;
            true
        });
    }

    pub(super) fn enemy_turn(&mut self, i: usize) {
        // A carried enemy skips its whole turn, including hidden route waits.
        if self.actors[i].enemy_carrier.is_some() {
            self.actors[i].moving = false;
            return;
        }
        self.slide_to_stand(i);
        let now = self.time();
        let unbalanced = self.balance_turn(i);
        let a = &self.actors[i];
        let stunned = a.flag(Flag::Stun);
        let winding = self.enemy_attack_step(i, now, stunned, unbalanced);
        if !self.actors[i].alive {
            return;
        }
        let held = self.actors[i].held_turns > 0;
        self.actors[i].held_turns = self.actors[i].held_turns.saturating_sub(1);
        if stunned && !self.actors[i].hidden {
            self.actors[i].stand = f64::NEG_INFINITY;
            // a stun interrupts the cast the hold stands for, unless the cast is immune to it
            if !self.actors[i].held_through_stun {
                self.actors[i].held_turns = 0;
            }
            self.advance(i, true);
            return;
        }
        // An enemy that cannot be blocked lets go of its blocker. The blocker's side (losing the ability to
        // block, finding a new enemy) runs in the blocker's own turn.
        let enemy = &self.actors[i];
        if enemy.blocker.is_some() {
            if [Flag::Unblockable, Flag::Levitate, Flag::Fear]
                .into_iter()
                .any(|flag| enemy.flag(flag))
            {
                self.unblock(i);
            } else {
                self.advance(i, true);
                return;
            }
        }
        if now < self.actors[i].pause_until || self.actors[i].flag(Flag::NoMove) {
            self.advance(i, true);
            return;
        }
        // Fear is checked after the attack: a retaliation can apply it before this same enemy
        // takes its movement step.
        if self.actors[i].flag(Flag::Fear) && !self.actors[i].hidden {
            let a = &self.actors[i];
            if winding || held || a.stand > now || unbalanced || a.flag(Flag::Unbalanced) {
                self.actors[i].moving = false;
            } else {
                self.move_feared(i);
            }
            self.tick_astray(i);
            return;
        }
        if self.actors[i].fear_move.take().is_some() {
            self.actors[i].route.path.clear();
        }
        let a = &self.actors[i];
        let standing = winding
            || unbalanced
            || held
            || a.stand > now
            || a.buffs.iter().any(|buff| buff.hold_route_movement);
        self.advance(i, standing);
    }
    /// Tick the attack clock even when no attack can start. Return whether a
    /// wind-up currently holds the enemy on its route.
    fn enemy_attack_step(&mut self, i: usize, now: f64, stunned: bool, unbalanced: bool) -> bool {
        let a = &mut self.actors[i];
        // Most enemies on most frames: walking, the attack ready, and nobody blocking them to strike.
        if !(stunned || unbalanced || a.hidden || a.swinging || a.cast_timed)
            && a.cooldown_elapsed()
            && a.blocker.is_none()
            && a.wave.attack_profile.is_none()
            && a.wave.attack_turn.is_none()
            && a.pending_mode.is_none()
            && a.swing.targets.is_empty()
            && a.palsy_deadline == f64::INFINITY
            && a.enemy.as_ref().is_some_and(|d| {
                d.melee && d.dmg_type != DamageType::Heal && !d.own_combat_cooldown(a.enemy_mode)
            })
        {
            a.attack_streak = None;
            return false;
        }
        let frame = self.frame();
        let a = &mut self.actors[i];
        let d = a.enemy.clone().unwrap();
        let mut wave = a.enemy_attack_profile();
        // Hidden enemies pause both attack clocks. Stun interrupts the wind-up while both clocks advance.
        let (previous, turn) = (a.cd.wait, a.attack_turn);
        let (mut ready, other_ready) = a.advance_attacks(!a.hidden);
        if (!ready || a.cast_timed) && !a.swinging && a.cast_ends(now) {
            a.end_cast_cooldown();
            ready |= a.cooldown_elapsed() && !a.swing_free;
        }
        if d.own_combat_cooldown(a.enemy_mode) {
            if a.blocker.is_some() != a.cd_of_combat
                && (stunned || (!a.swinging && a.held_turns == 0 && now >= a.attack_state_until - 1e-9))
            {
                a.cd_of_combat = !a.cd_of_combat;
                std::mem::swap(&mut a.cd, &mut a.other_cd);
                ready = other_ready;
            }
        }
        if stunned || a.hidden || unbalanced {
            a.cut_attack(f64::NEG_INFINITY);
        }
        ready &= !a.swinging;
        let settles = a.pending_mode.is_some();
        if settles {
            // The mode it is leaving says whether the attack can begin.
            ready = if a.attack_cycle() { ready && a.left_attack(now) } else { a.attack_cooldown() <= a.attack_lead() + 1e-9 };
            a.settle_enemy_mode(now, ready);
        }
        if stunned || a.hidden || unbalanced || a.blocker.is_none() {
            a.attack_streak = None;
        }
        if a.swinging && (stunned || a.hidden || unbalanced) {
            a.swinging = false;
            a.swing = SwingTargets::default();
        }
        if !stunned && !a.hidden && !unbalanced {
            if wave.suppress || d.dmg_type == DamageType::None || a.s.atk <= 0. {
                // Only the wind-up flag is cleared; the old targets are kept.
                a.swinging = false;
            } else if a.enemy_attack_disabled() {
                if a.swinging {
                    a.cut_attack(now);
                }
                a.swinging = false;
                a.swing = SwingTargets::default();
            }
        }
        let a = &self.actors[i];
        if stunned || unbalanced || a.hidden || a.enemy_attack_disabled() {
            return false;
        }
        let radius = if let Some(radius) = wave.radius {
            radius
        } else if d.melee || wave.melee {
            0.
        } else {
            d.range_radius
        };
        let has_attack =
            |u: &Actor| !wave.suppress && d.dmg_type != DamageType::None && u.s.atk > 0.;
        let mut may_attack = has_attack(a);
        let skill = a.wave.attack_turn.zip(d.ability.as_ref());
        // A melee attack without a blocker cannot lock anything. Keep pending
        // swings, stale locks and palsy cleanup on the normal path. Skills and
        // enemy healing can operate without an opponent in attack range.
        if skill.is_none()
            && (!may_attack
                || (radius <= 0.
                    && a.blocker.is_none()
                    && d.dmg_type != DamageType::Heal
                    && !a.swinging
                    && a.swing.targets.is_empty()
                    && a.palsy_deadline == f64::INFINITY))
        {
            return false;
        }
        // Asked only of an enemy that may begin something. Without a timed cycle the cooldown says it (`cycle`).
        let ready = ready && (settles || a.left_attack(now));
        // Start the full cooldown when casting begins. The strike and
        // the end of the attack follow at their respective delays.
        let (free, blocked) = d.basic_attacks(a.enemy_mode);
        let cycle = if a.blocker.is_some() { blocked } else { free }.filter(|t| t.cycle);
        let in_streak = a.attack_streak == Some(a.seq);
        // Outside the timed attack cycle use the enemy's own wind-up or the clip fallback.
        // With no known clip, strike immediately.
        let wind = if cycle.is_none() {
            a.attack_swing().map_or(0., |(wind, _)| wind)
        } else {
            0.
        };
        let mut winding = false;
        // An enemy picks a skill on the frame its main attack is ready and casts it at once in place of the
        // attack, with no attack wind-up. A skill without its own trigger needs the attack's target
        // (`own_only` when there is none). A stunned, frozen, levitated, palsied, sleeping or disarmed enemy
        // does neither, and a cast in progress or the frame after it holds the search. The cast restarts the
        // main attack's full interval from its own frame. An enemy with no attack of its own only waits for
        // the skill. One whose attack is empty while unblocked does the same, and its cooldown, which belongs
        // to the blocked attack, is left alone.
        let empty_attack = a.wave.empty_attack && a.blocker.is_none();
        let attack_ready = !a.swinging
            && if empty_attack {
                a.left_attack(now)
            } else if cycle.is_some() {
                ready
            } else {
                a.attack_cooldown() <= wind + 1e-9
            };
        if let Some((attack_turn, ability)) = skill
            && a.held_turns == 0
            // the timed cycle starts its next attack on the frame it is ready whatever the stand after the last hit
            // (which runs a frame past it): the skill is picked on that same frame; a palsy's stand still holds it
            && if cycle.is_some() { now + 1e-9 >= a.palsying_until } else { a.stand <= now }
            && (!may_attack || attack_ready)
        {
            let own_only = !may_attack
                || empty_attack
                || self
                    .enemy_main_targets(i, radius, self.attacks_ground_only(i), wave)
                    .next()
                    .is_none();
            if let Some(clip) = attack_turn(self, i, ability, own_only) {
                let a = &mut self.actors[i];
                if may_attack && !empty_attack {
                    let (iv, period) = (a.interval(), a.attack_period());
                    let (left, period) = if cycle.is_some() { (iv, iv) } else { (period + wind, period) };
                    a.cd.period = period;
                    a.wait_for_attack(left);
                }
                a.swinging = false;
                a.swing = SwingTargets::default();
                a.hold_turns(cast_turns(a.frame(), clip));
                return false;
            }
            // A skill that declined to cast may still have changed its owner.
            let a = &self.actors[i];
            may_attack = !a.hidden && !a.enemy_attack_disabled() && has_attack(a);
            wave = a.enemy_attack_profile();
        }
        let a = &self.actors[i];
        if may_attack && (a.swinging || !a.combat_barred()) {
            if d.dmg_type == DamageType::Heal {
                if a.cooldown_elapsed() && (ready || cycle.is_none()) {
                    self.enemy_heal(i, d.range_radius);
                }
            } else if if cycle.is_some() {
                !a.swinging && !ready
            } else {
                a.attack_cooldown() > wind + 1e-9
            } {
                self.actors[i].swinging = false;
                self.actors[i].swing = SwingTargets::default();
            } else {
                // A skill cast occupies the attack turn: the main attack starts only once the cast is over.
                if !a.swinging && a.held_turns == 0 {
                    let mut tg: Vec<_> = self
                        .enemy_main_targets(i, radius, self.attacks_ground_only(i), wave)
                        .collect();
                    if selects_at_strike(cycle) {
                        // only the input target: the attack finds its targets at the strike
                        self.sort_enemy_attack_targets(i, &mut tg);
                        tg.truncate(1);
                    } else if !tg.is_empty() {
                        self.lock_enemy_targets(i, wave, &mut tg);
                    }
                    if !tg.is_empty() && let Some(ability) = self.actors[i].enemy_ability().cloned() {
                        let mode = self.actors[i].enemy_mode;
                        (self.registry.waves.attack_begins)(self, i, &ability);
                        if self.actors[i].enemy_mode != mode {
                            return false;
                        }
                    }
                    if let Some(t) = cycle.filter(|_| !tg.is_empty()) {
                        let t = if in_streak { t.continued() } else { *t };
                        let (iv, slow) = (self.actors[i].interval(), self.actors[i].slow_down());
                        let a = &mut self.actors[i];
                        a.swing_timing = Some(t);
                        a.attack_streak = Some(a.seq);
                        a.cd.period = iv;
                        a.wait_for_attack(a.attack_cooldown().max(iv));
                        a.strike_tick = self.tick + t.strike_ticks(frame, iv, slow);
                        a.cast_timed = !t.group;
                        a.cast_seconds = t.swing(iv, slow).1;
                        a.attack_state_until = now + f64::from(t.cast_ticks(frame, iv, slow)) * frame.seconds;
                    } else if !tg.is_empty() && previous.left(turn, frame.seconds) < wind {
                        self.actors[i].wait_for_attack(wind);
                    }
                    if !tg.is_empty() {
                        let a = &mut self.actors[i];
                        a.swing_free = a.blocker.is_none() && !a.fixed_device;
                    }
                    let palsied = self.actors[i].attrs.has_palsy;
                    self.actors[i].palsy_deadline = if palsied && !tg.is_empty() {
                        now + 2.
                    } else {
                        f64::INFINITY
                    };
                    self.actors[i].swinging = !tg.is_empty();
                    self.actors[i].swing = SwingTargets {
                        targets: self.lock(&tg),
                        missed: !tg.is_empty() && self.roll_miss(i, d.dmg_type),
                    };
                }
                if self.actors[i].swinging
                    && now + 1e-9 >= self.actors[i].palsy_deadline
                    && self.interrupt_palsy(i)
                {
                    let a = &mut self.actors[i];
                    a.swinging = false;
                    a.swing = SwingTargets::default();
                    a.palsy_deadline = f64::INFINITY;
                }
                // With known attack timing, end the pre-cast wait early if
                // every locked target has already died.
                if cycle.is_some_and(|t| t.interrupt)
                    && self.actors[i].swinging
                    && !self.actors[i].swing.targets.iter().any(|&target| self.stands(target))
                {
                    let a = &mut self.actors[i];
                    a.swinging = false;
                    a.swing = SwingTargets::default();
                    a.cut_attack(now);
                    a.cd.wait = Deadline::default();
                }
                if !self.actors[i].swing.targets.is_empty() {
                    if if cycle.is_some() {
                        self.tick < self.actors[i].strike_tick
                    } else {
                        !self.actors[i].cooldown_elapsed()
                    } {
                        winding = !d.attack_moves;
                    } else {
                        self.actors[i].swinging = false;
                        self.enemy_attack(i, radius, wave);
                    }
                }
            }
        }
        winding
    }

    /// Targets as an attack locks them: a unit's slot and its deployment. A unit deployed again is another target.
    fn lock(&self, targets: &[usize]) -> Vec<(usize, u32)> {
        targets.iter().map(|&j| (j, self.actors[j].seq)).collect()
    }

    /// The locked target is alive, in the deployment the attack locked.
    fn stands(&self, (j, deployment): (usize, u32)) -> bool {
        self.actors[j].alive && self.actors[j].seq == deployment
    }

    /// The targets an enemy's attack keeps, out of everyone it can reach: the first by its priority up to its
    /// target count, or the ones its own selector takes.
    fn lock_enemy_targets(&mut self, i: usize, wave: EnemyAttackProfile, tg: &mut Vec<usize>) {
        self.sort_enemy_attack_targets(i, tg);
        tg.truncate(self.enemy_target_count(i, wave));
        if let Some(ability) = self.actors[i].enemy_ability().cloned() {
            (self.registry.waves.lock_targets)(self, i, &ability, tg);
        }
    }

    fn attacks_ground_only(&self, i: usize) -> bool {
        let a = &self.actors[i];
        a.enemy_definition().is_some_and(|d| d.no_air_targets || d.ground_only_modes >> a.enemy_mode & 1 == 1)
    }

    fn enemy_target_count(&self, i: usize, wave: EnemyAttackProfile) -> usize {
        let base = wave.max_targets.unwrap_or(1) as f64;
        (base + self.actors[i].add(Attr::MaxTargets).floor()).max(1.) as usize
    }

    fn enemy_attack(&mut self, i: usize, radius: f64, wave: EnemyAttackProfile) {
        let d = self.actors[i].enemy.clone().unwrap();
        let SwingTargets { targets: mut locked, missed } = std::mem::take(&mut self.actors[i].swing);
        locked.retain(|&target| self.stands(target));
        let locked = locked.into_iter().map(|(j, _)| j);
        let aim = self.actors[i].swing_timing.filter(|t| t.select != 0).map(|t| t.aim);
        let mut tg: Vec<_> = match aim {
            None => locked
                .filter(|&j| {
                    let blocks = self.actors[i].blocker == Some(j) && !(radius > 0. && wave.block_free);
                    !self.actors[j].hidden || blocks
                })
                .collect(),
            Some(aim @ (Retarget::Search | Retarget::Keep)) => {
                let mut found: Vec<_> = self
                    .enemy_main_targets(i, radius, self.attacks_ground_only(i), wave)
                    .collect();
                if !found.is_empty() {
                    self.lock_enemy_targets(i, wave, &mut found);
                }
                if aim == Retarget::Keep {
                    keep_input(&mut found, { locked }.next());
                }
                found
            }
            Some(_) => locked.collect(),
        };
        let fire_at_tile = tg.is_empty() && wave.no_target == NoTarget::FireAtTile;
        if tg.is_empty() && !fire_at_tile {
            if wave.no_target == NoTarget::Cancel {
                let now = self.time();
                self.actors[i].cut_attack(now);
                self.actors[i].cd.wait = Deadline::default();
            }
            return;
        }
        self.on_enemy_attack_start(i, &mut tg);
        if !self.actors[i].alive || self.actors[i].flag(Flag::Stun) {
            return;
        }
        if self.interrupt_palsy(i) {
            return;
        }
        // The attack under way is the blocked one when the enemy was blocked as it began.
        let a = &self.actors[i];
        let shot_speed = wave.projectile_speed.or_else(|| d.shot_speed(a.enemy_mode, a.cd_of_combat));
        let mut profile = StrikeProfile {
            damage: d.dmg_type,
            attack_scale: 1.,
            heal_scale: 1.,
            element_heal_ratio: 0.,
            hits: 1,
            splash_radius: 0.,
            ranged: shot_speed.is_some(),
            projectile: Projectile::None,
            priority: None,
            max_targets: self.enemy_target_count(i, wave),
            defer_hit: false,
            preserve_ammo: false,
            spell_targets: false,
            bonus_arts_scale: 0.,
        };
        self.on_before_attack(i, &mut tg, false, &mut profile);
        if (tg.is_empty() && !fire_at_tile) || !self.actors[i].alive {
            return;
        }
        tg.retain(|&j| self.actors[j].alive);
        self.record_skill_attack(i);
        let cast = self.released_attack(i, missed);
        let deployments = self.lock(&tg);
        for &j in &tg {
            if profile.defer_hit {
                continue;
            }
            if let Some(speed) = shot_speed {
                let mut impact = UnitImpact::default();
                impact.cast = Some(cast);
                impact.splash = profile.splash_radius;
                self.launch(
                    i,
                    j,
                    speed,
                    profile.attack_scale,
                    profile.damage,
                    profile.hits,
                    impact,
                );
            } else if self.actors[i].alive && self.actors[j].alive {
                for _ in 0..profile.hits {
                    if !self.actors[j].alive {
                        break;
                    }
                    self.attack_damage_with_skill(
                        cast,
                        j,
                        profile.damage,
                        self.actors[i].s.atk * profile.attack_scale,
                        AttackPath::Melee,
                        false,
                    );
                }
            }
        }
        self.on_attack(i, &tg, false, Some((cast, &deployments)));
        let a = &self.actors[i];
        let second = a.swing_timing.filter(|_| a.attack_cycle()).map_or(0, |t| {
            t.follow_ticks(self.frame(), a.interval(), a.slow_down()).delay(1)
        });
        if second > 0 {
            let (owner, mode, scale) = (a.seq, a.enemy_mode, profile.attack_scale);
            self.after_effect(f64::from(second) * self.dt(), false, move |b| {
                let a = &b.actors[i];
                if !a.alive || a.seq != owner || a.enemy_mode != mode || a.attack_state_until < b.time() - 1e-9 {
                    return;
                }
                for target in deployments {
                    if b.stands(target) && b.actors[i].alive {
                        let amount = b.actors[i].s.atk * scale;
                        b.attack_damage_with_skill(cast, target.0, profile.damage, amount, AttackPath::Melee, false);
                    }
                }
            });
        }
        if !self.actors[i].attack_cycle() {
            // This attack starts its cooldown on the strike.
            let a = &mut self.actors[i];
            a.wait_for_attack(a.attack_period());
        }
        if d.attack_moves {
            return;
        }
        let now = self.time();
        let a = &mut self.actors[i];
        a.stand = if a.attack_cycle() {
            // It walks again from the frame it can look for its next attack (`left_attack`).
            a.attack_state_until + if a.swing_free { 1.5 } else { 0.5 } * a.dt()
        } else {
            // The interval as it is now: the hit itself may have changed the attacker's speed.
            now + d.attack_swing(None, a.interval(), a.slow_down()).map_or(0.35, |(_, rest)| rest)
        };
    }
    pub fn sort_enemy_attack_targets(&self, i: usize, tg: &mut [usize]) {
        if tg.len() < 2 {
            return;
        }
        let bl = self.actors[i]
            .blocker
            .filter(|_| !self.enemy_ignores_blocker(i));
        tg.sort_by(|&j, &k| {
            let a = &self.actors[j];
            let b = &self.actors[k];
            let order = |u: &Actor| u.enemy_target_priority().1;
            (Some(j) != bl)
                .cmp(&(Some(k) != bl))
                .then_with(|| targeting::diff(b.s.taunt, a.s.taunt))
                .then_with(|| order(b).cmp(&order(a)))
        });
    }

    /// Whether an enemy may select an allied unit; `ranged` adds the concealment rules.
    fn enemy_ignores_blocker(&self, i: usize) -> bool {
        self.actors[i].enemy_attack_profile().block_free
    }
    /// The targets the enemy's main attack would lock now: its blocker (and, ranged, the others in reach), or those
    /// in its attack range when unblocked.
    fn enemy_main_targets(
        &self,
        i: usize,
        radius: f64,
        no_air: bool,
        wave: EnemyAttackProfile,
    ) -> impl Iterator<Item = usize> {
        let a = &self.actors[i];
        let ranged = radius > 0.;
        let blocker = a.blocker.filter(|_| !(ranged && wave.block_free));
        let near = move |b: &Actor| {
            b.alive && !b.hidden && !b.device && b.overlaps_circle(a.x, a.y, radius)
        };
        // Keep the blocker's normal position in encounter order when in range.
        // Only a living blocker outside that search is appended at the end.
        let extra = blocker.filter(|&j| {
            let b = &self.actors[j];
            b.alive && (!ranged || b.is_enemy() || !near(b))
        });
        let ground = no_air || wave.no_air_targets || wave.ground_targets;
        ranged
            .then(|| self.deployed_units())
            .into_iter()
            .flatten()
            .filter_map(move |(j, b)| {
                (near(b) && (Some(j) == blocker || self.enemy_can_target(i, j, true))).then_some(j)
            })
            .chain(extra)
            .filter(move |&j| {
                (!ground || !self.actors[j].is_flying())
                    && (!wave.ground_targets || self.grid.low(self.actors[j].tile()))
            })
    }
    pub fn enemy_can_target(&self, i: usize, j: usize, ranged: bool) -> bool {
        let a = &self.actors[j];
        if !a.is_default_ally() || !a.alive || a.hidden {
            return false;
        }
        if a.flag(Flag::Untargetable) || a.flag(Flag::Invulnerable) || a.flag(Flag::Sleep) {
            return false;
        }
        if ranged
            && (a.flag(Flag::Stealth) || a.flag(Flag::Camou))
            && (self.actors[i].blocker != Some(j) || self.enemy_ignores_blocker(i))
        {
            return false;
        }
        !a.flag(Flag::Liftoff) || self.actors[i].is_flying()
    }
    pub fn linked_projectile(
        &mut self,
        source: usize,
        target: usize,
        speed: f64,
        hit: impl Fn(&mut Battle, usize, usize, (f64, f64)) + 'static,
    ) -> u64 {
        self.linked_projectile_from(source, self.actors[source].position(), target, speed, hit)
    }

    pub fn linked_projectile_from(
        &mut self,
        source: usize,
        from: (f64, f64),
        target: usize,
        speed: f64,
        hit: impl Fn(&mut Battle, usize, usize, (f64, f64)) + 'static,
    ) -> u64 {
        let owner = self.deployed_ref(source);
        let id = self.projectile_from(source, from, target, speed, false, move |b, target, x, y| {
            if let (Some(i), Some(j)) = (owner.live(b), target) {
                hit(b, i, j, (x, y));
            }
        });
        self.shots.last_mut().unwrap().bound = Some(owner.1);
        id
    }

    /// Kit projectile fired from an actor or a previous landing point.
    pub fn projectile_from(
        &mut self,
        source: usize,
        from: (f64, f64),
        target: impl Into<EnemyShotTarget>,
        speed: f64,
        hit_dead: bool,
        on_hit: impl Fn(&mut Battle, Option<usize>, f64, f64) + 'static,
    ) -> u64 {
        let id = self.enemy_projectile(source, target.into(), speed, hit_dead, on_hit);
        let shot = self
            .shots
            .last_mut()
            .expect("enemy_projectile appended a shot");
        (shot.x, shot.y) = from;
        id
    }

    pub(super) fn launch(
        &mut self,
        i: usize,
        j: usize,
        throw: impl Into<Throw>,
        scale: f64,
        kind: DamageType,
        hits: usize,
        impact: unit_runtime::UnitImpact,
    ) {
        self.launch_attack(
            i,
            Some(j),
            self.actors[j].position(),
            throw.into(),
            FlyingAttack {
                kind,
                scale,
                hits,
                impact,
            },
        );
    }

    // A projectile skill can fire at a fixed position if no locked target survived.
    // The projectile then has no primary victim.
    pub(super) fn spell_at_input_position(&mut self, i: usize, point: (f64, f64)) {
        let c = self.actors[i].op.as_ref().unwrap();
        let Some(k) = c.skill.as_ref().filter(|k| k.attack.emit_to_input_position) else {
            return;
        };
        let Some(throw) = self.attack_projectile(i, k.attack.projectile, false).throw() else {
            return;
        };
        let mut damage = FlyingAttack {
            kind: k.attack.damage.unwrap_or(c.profile.damage),
            scale: k.attack.attack_scale.unwrap_or(1.),
            hits: 1,
            impact: self.unit_impact(i, 0),
        };
        self.end_attack_cast(i);
        self.record_skill_attack(i);
        damage.impact.cast = Some(self.released_attack(i, false));
        self.launch_attack(i, None, point, throw, damage);
        self.emit_skill_attack(i, &[]);
        self.on_skill_attack_performed(i, &[]);
        self.on_attack_end(i);
    }

    fn launch_attack(
        &mut self,
        i: usize,
        target: Option<usize>,
        (tx, ty): (f64, f64),
        Throw { speed, wait }: Throw,
        mut damage: FlyingAttack,
    ) {
        damage.record_launch(self, i);
        let a = &self.actors[i];
        self.next_skill_shot += 1;
        let bound = damage.impact.is_skill() && a.skill_definition().is_some_and(|k| k.stops_with_source)
            || self.attack_state(i).is_some_and(|(_, t)| t.is_some_and(|t| t.bound))
            || a.enemy.as_ref().is_some_and(|d| d.shot_bound(a.enemy_mode, a.cd_of_combat));
        self.shots.push(Shot {
            bound: bound.then_some(a.seq),
            launched: self.tick,
            source: Some(i),
            removable: true,
            // Resolve the impact at a lost target’s last position.
            hit_dead: true,
            tx,
            ty,
            a: i,
            target,
            seq: target.map_or(0, |j| self.actors[j].seq),
            x: a.x,
            y: a.y,
            speed,
            base_speed: speed,
            age: 0.,
            max_age: if speed > 0. { DEFAULT_PROJECTILE_AGE } else { wait },
            linger: 0.,
            landed: false,
            impact: ShotImpact::Attack {
                id: self.next_skill_shot,
                damage,
                on_hit: None,
            },
        });
    }

    // Resolve the thrown attack on hit, then let the unit's kit continue the flight.
    fn throw_boomerang(
        &mut self,
        source: usize,
        target: usize,
        speed: f64,
        mut damage: FlyingAttack,
    ) {
        damage.record_launch(self, source);
        let actor = &mut self.actors[source];
        let deployment = actor.seq;
        if actor.boomerangs_out.0 != deployment {
            actor.boomerangs_out = (deployment, 0);
        }
        actor.boomerangs_out.1 += 1;
        let from = actor.position();
        let flight = ReturningAttack {
            damage,
            sent_back: Rc::new(Cell::new(false)),
        };
        self.projectile_from(
            source,
            from,
            target,
            speed,
            true,
            move |battle, target, x, y| {
                let point = (x, y);
                if target.is_some() || flight.damage.impact.splash > 0. {
                    flight.damage.hit(battle, source, target, point, None);
                }
                let mut handled = false;
                battle.on_boomerang_onward(source, &flight, target, point, &mut handled);
                if !handled {
                    flight.come_back(battle, point);
                }
            },
        );
    }

    pub(super) fn launcher_gone(&self, i: usize, impact: UnitImpact) -> bool {
        let a = &self.actors[i];
        impact.launch.is_some() && (!a.alive || a.seq != impact.attack().deployment)
    }

    pub fn shot_atk(&self, i: usize, impact: UnitImpact) -> f64 {
        match impact.launch {
            Some(l) if l.fixed || self.launcher_gone(i, impact) => l.atk,
            _ => self.actors[i].s.atk,
        }
    }

    fn read_splash_radius(&self, source: usize, impact: &mut UnitImpact) {
        if impact.live_splash {
            impact.splash = self.actors[source]
                .op
                .as_ref()
                .unwrap()
                .profile
                .splash_radius;
        }
    }

    fn strike(
        &mut self,
        i: usize,
        j: usize,
        kind: DamageType,
        scale: f64,
        hits: usize,
        mut impact: unit_runtime::UnitImpact,
        contact: Contact,
    ) {
        if !matches!(contact, Contact::Later { .. }) {
            self.on_attack_begin(i);
        }
        let c = self.actors[i].op.clone();
        impact.attack_scale = scale;
        impact.main_target = Some(j);
        self.put_attack_buffs(i, j, impact);
        let scale = scale * self.actors[i].mul(Attr::AtkScaleMul);
        let profile_scale = self.unit_attack_scale(i, j, impact);
        let atk = self.shot_atk(i, impact);
        let funnel = self.unit_funnel_scale(i, j, impact);
        let hits = c
            .as_ref()
            .filter(|_| !impact.is_skill() && !matches!(contact, Contact::Later { .. }))
            .and_then(|unit| unit.attack_hit_count)
            .map_or(hits, |count| count(self.actors[i].content(), hits));
        let body_hits = match impact.funnel {
            Some(unit_runtime::FunnelImpact::Primary) => 1,
            Some(unit_runtime::FunnelImpact::Secondary) => 0,
            Some(unit_runtime::FunnelImpact::Released) | None => hits,
        };
        let released = matches!(impact.funnel, Some(unit_runtime::FunnelImpact::Released));
        let profile_scale = if released {
            profile_scale * funnel.unwrap_or(1.)
        } else {
            profile_scale
        };
        // Each strike uses current ATK and blocking. The volley shares one critical roll.
        let rereads = c.as_ref().is_some_and(|unit| unit.profile.ranged_scale.is_some());
        let deal = move |b: &mut Battle, later: bool| {
            let mut amt = if later {
                let profile_scale = if rereads { b.unit_attack_scale(i, j, impact) } else { profile_scale };
                b.shot_atk(i, impact) * impact.attack_scale * b.actors[i].mul(Attr::AtkScaleMul) * profile_scale
            } else {
                atk * scale * profile_scale
            };
            let mut stun = None;
            // These bonuses only apply to damage against enemies.
            if let Some(c) = b.actors[i].op.as_ref().filter(|_| b.actors[j].is_enemy()) {
                let a = &b.actors[i];
                let t = &b.actors[j];
                let (dy, dx) = (t.y.round() - a.y, t.x.round() - a.x);
                let front = match a.dir.as_str() {
                    "LEFT" => dx == -1. && dy == 0.,
                    "UP" => dx == 0. && dy == 1.,
                    "DOWN" => dx == 0. && dy == -1.,
                    _ => dx == 1. && dy == 0.,
                };
                for talent in &c.talents {
                    if let Some(s) = talent.outgoing_hit(
                        &mut amt,
                        t.hp.get() / t.s.hp,
                        true,
                        front,
                        &mut b.rng,
                    ) {
                        stun = Some(s);
                    }
                }
            }
            let amount = b.attack_damage_with_skill(
                impact.attack(),
                j,
                kind,
                amt,
                impact.path,
                impact.is_skill(),
            );
            if let Some(s) = stun {
                b.status(i, j, Status::Stun, s);
            }
            amount
        };
        let first = impact.strike;
        for n in 0..body_hits {
            if !self.actors[j].alive {
                break;
            }
            impact.strike = first + n;
            if n > 0 {
                self.put_attack_buffs(i, j, impact);
            }
            impact.main_damage_dealt += deal(self, n > 0);
            self.on_strike_hit(i, j, impact);
        }
        if let Contact::Later { last } = contact {
            if last {
                self.on_attack_hit(i, j, impact);
            }
            return;
        }
        if let Some(addition) = funnel.filter(|_| !released) {
            for _ in 0..hits {
                if !self.actors[j].alive {
                    break;
                }
                let mut damage =
                    DamageEvent::classified(
                        Some(i), kind, atk * scale * profile_scale * addition,
                        DamagePath::Ranged,
                        AttackType::Normal,
                    );
                damage = impact.attack().bind(damage);
                damage.is_skill = impact.is_skill();
                damage.tags = vec!["funnel"];
                self.deal_funnel_damage(j, damage);
            }
        }
        impact.strike = first;
        let whole = matches!(contact, Contact::Whole(_));
        if let Contact::Whole(Some(action)) = contact {
            action(self, Landing { point: self.actors[j].position(), impact });
        }
        self.on_main_attack_hit(i, j, impact);
        self.read_splash_radius(i, &mut impact);
        if impact.splash > 0. {
            let (x, y) = (self.actors[j].x, self.actors[j].y);
            self.splash(i, Some(j), (x, y), impact, kind, atk * scale);
        }
        if let Some(chain) = impact.chain {
            self.chain_damage(i, j, kind, atk * scale, chain, impact.attack());
        }
        self.schedule_aftershocks(i, self.actors[j].position(), impact);
        if whole {
            self.on_attack_hit(i, j, impact);
        }
        self.on_attack_landed(i, self.actors[j].position(), impact);
    }
    fn put_attack_buffs(&mut self, i: usize, j: usize, impact: UnitImpact) {
        if let Some(c) = &self.actors[i].op {
            let skill_status = c
                .skill
                .as_ref()
                .filter(|_| impact.is_skill())
                .and_then(|skill| skill.attack.hit_status.as_ref());
            let status = skill_status.or(c.profile.status.as_ref()).map(|s| (s.status, s.duration));
            if let Some((status, duration)) = status {
                self.status(i, j, status, duration);
            }
        }
        self.on_attack_buffs(i, j, impact);
    }

    pub fn record_skill_attack(&mut self, unit: usize) {
        let now = self.time();
        self.actors[unit].record_attack(now);
    }

    pub fn emit_skill_attack(&mut self, unit: usize, targets: &[usize]) {
        self.on_attack(unit, targets, true, None);
    }

    /// One tick of the skill clock: content tick, duration, time recovery, then the automatic cast rules.
    fn skill_tick(&mut self, i: usize, c: &UnitContent, k: &SkillContent) {
        let a = &mut self.actors[i];
        if a.charges < k.charges && a.sp > a.sp_cost(k) {
            a.normalize_sp(k);
        }
        let timed = matches!(
            k.kind,
            SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
        );
        // A duration expiring during this pass still occupies this frame.
        let recovering = !(a.active && timed) && a.last_spell_end != Some(self.tick);
        if self.actors[i].active {
            self.on_skill_tick(i, k);
            // The duration still counts this tick down when the tick hook runs, and `active` is checked again
            // before the skill is ended.
            if matches!(k.kind, SkillKind::Duration | SkillKind::Ammo)
                && self.actors[i].duration.finite()
                && self.actors[i].closing_from != self.tick
            {
                if self.actors[i].advance_skill_time() && self.actors[i].active {
                    self.end_skill(i);
                }
            } else if k.ends_on_landing
                && self.actors[i].last_round
                // the wait takes at least the frame after the shot
                && self.tick > self.actors[i].closing_from + 1
                && !self.last_round_flying(i)
            {
                self.end_skill(i);
            }
        }
        let a = &self.actors[i];
        if k.sp_type == SpType::Time && a.alive {
            self.tick_sp(i, c, k, recovering);
        }
        let a = &self.actors[i];
        if !k.trigger_allies && k.replacement.is_none() && (a.charges == 0 || a.active) {
            return;
        }
        let now = self.time();
        if k.manual && self.actors[i].skill_trigger(k).0 == SkillTrigger::Official {
            return;
        }
        let a = &self.actors[i];
        if !a.alive || a.flag(Flag::Stun) {
            return;
        }
        // A replacement skill took its target when it was cast and is not checked again here.
        // Only other ally-triggered skills drop out.
        let pending = a.active && matches!(k.kind, SkillKind::Instant | SkillKind::Charges);
        if pending
            && k.replacement.is_none()
            && k.trigger_allies
            && a.skill_trigger(k).0 != SkillTrigger::SkillRange
            && !self.ally_trigger_satisfied(i, k)
        {
            self.end_skill(i);
            let a = &mut self.actors[i];
            a.charges = (a.charges + 1).min(k.charges);
            if a.charges >= k.charges {
                a.sp = a.sp_cost(k);
            }
        }
        // While its ability is not casting, an auto replacement skill searches with its trigger every
        // `search_period`, whatever the SP. It registers when it finds targets and the skill is usable.
        if let Some(r) = k.replacement.filter(|r| r.register == Register::OnTick) {
            let a = &self.actors[i];
            if a.active || a.spell_pending || self.tick < a.trigger_ready_tick {
                return;
            }
            self.actors[i].trigger_ready_tick = self.tick + r.search_period;
            if self.replacement_found(i, k)
                && !self.actors[i].replacing
                && self.actors[i].ready(k, now)
            {
                self.register_replacement(i, k);
            }
            return;
        }
        let a = &self.actors[i];
        if !a.ready(k, now) {
            return;
        }
        if !timed && !k.attack.enabled && now < a.next_cast - 1e-9 {
            return;
        }
        if k.casts_on_tick() {
            self.sync_range(i);
        }
        match self.tick_rule_satisfied(i, k) {
            Some(true) => {
                self.activate(i, k);
            }
            Some(false) => {}
            None => {
                if self.actors[i].skill_trigger(k).0 == SkillTrigger::Default
                    && (c.profile.no_attack || c.profile.no_attack_unless_skill)
                {
                    self.sync_range(i);
                    if self.default_condition(i, k, None) {
                        self.activate(i, k);
                    }
                }
            }
        }
    }
    /// Each seat resolves ordinary and predefined deployment before its skills.
    pub(super) fn official_poll_pass(&mut self) {
        // Check starting units in deployment order, then later arrivals.
        // Stop checking a player's units after the first successful cast.
        let scheduler_tick = ((self.lead_in - 1e-9) / self.dt()).ceil() as u32;
        let elapsed = self.tick.saturating_sub(scheduler_tick);
        if elapsed == 0 || !elapsed.is_multiple_of(self.frame().wait(AUTO_CAST_POLL)) {
            return;
        }
        let mut units = std::mem::take(&mut self.poll_units);
        for seat in 0..=self.seat_deployments.len() {
            let player = if seat < self.seat_deployments.len() {
                self.ordinary_deployment_poll(seat);
                self.on_predefined_deployment_poll(seat);
                Some(seat)
            } else {
                None
            };
            units.clear();
            units.extend(self.deployed_units().filter_map(|(i, a)| {
                (a.field_owner == player
                    && a.op
                        .as_ref()
                        .and_then(|c| c.skill.as_ref())
                        .is_some_and(|k| {
                            k.manual && a.skill_trigger(k).0 == SkillTrigger::Official
                        }))
                .then_some(i)
            }));
            units.sort_unstable_by_key(|&i| {
                let a = &self.actors[i];
                (a.poll_seq.unwrap_or(i64::MAX), a.seq, i)
            });
            for &i in &units {
                if let Some(content) = self.actors[i].op.clone()
                    && let Some(skill) = &content.skill
                    && self.official_poll(i, skill)
                {
                    break;
                }
            }
        }
        self.poll_units = units;
    }
    /// A blocked turn counts down and skips the check, even when the counter
    /// reaches zero. A cast blocks the next checks and ends this player's turn.
    fn official_poll(&mut self, i: usize, k: &SkillContent) -> bool {
        if let Some(block) = self.actors[i].poll_block {
            if block > 0 {
                self.actors[i].poll_block = Some(block - 1);
                return false;
            }
            self.actors[i].poll_block = None;
        }
        let now = self.time();
        let a = &self.actors[i];
        let timed = matches!(
            k.kind,
            SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
        );
        // Without an opening lead-in, the skill also waits for its own cast cooldown.
        let ready_at = if self.lead_in > 0. {
            now
        } else {
            f64::INFINITY
        };
        if !a.alive
            || !a.ready(k, ready_at)
            || (!timed && !k.attack.enabled && now < a.next_cast - 1e-9)
        {
            return false;
        }
        // Evaluate conditions in order and refresh the attack
        // range before the first condition that needs it.
        let mut synced = false;
        let mut hit = false;
        for &cond in &k.trigger_conditions {
            if !synced && Self::official_needs_attack(k, cond) {
                self.sync_range(i);
                synced = true;
            }
            if self.official_condition(i, k, cond) {
                hit = true;
                break;
            }
        }
        if !hit {
            return false;
        }
        if !synced {
            self.sync_range(i);
        }
        // The table row allows the cast; the skill's own trigger must still find its targets, or the skill keeps
        // its SP and the turn goes on.
        if !self.cast_trigger_allows(i, k) {
            return false;
        }
        if self.activate(i, k) {
            self.actors[i].poll_block = Some(AUTO_CAST_BLOCK_POLLS);
            return true;
        }
        false
    }
    /// An auto cast is allowed only when the skill's own trigger finds its targets.
    pub(super) fn cast_trigger_allows(&mut self, i: usize, k: &SkillContent) -> bool {
        match self.cast_trigger_found(i, k) {
            Ok(found) => found,
            Err(reason) => {
                self.fault.get_or_insert(reason);
                false
            }
        }
    }
    /// Whether a replacement skill's trigger finds its targets. A skill with its own trigger searches with
    /// it, the same search an auto cast asks; without one the attack's own search stands.
    fn replacement_found(&mut self, i: usize, k: &SkillContent) -> bool {
        if matches!(k.cast_trigger, Some(Some(_))) {
            self.sync_range(i);
            return self.cast_trigger_allows(i, k);
        }
        if k.trigger_allies {
            self.ally_trigger_satisfied(i, k)
        } else {
            self.sync_range(i);
            self.default_condition(i, k, None)
        }
    }
    /// The attack is ready and a replacement is registered: its ability takes the attack's place. The
    /// trigger searches again; finding nothing, the skill either unregisters (`cancel_if_search_failed`,
    /// the SP stays spent) or keeps waiting. Returns whether a normal attack follows this frame.
    fn replacement_attack(&mut self, i: usize, k: &SkillContent) -> bool {
        if !self.replacement_found(i, k) {
            if k.replacement.is_some_and(|r| r.cancel_if_search_failed) {
                self.actors[i].replacing = false;
            }
            return false;
        }
        self.before_attack = true;
        let cast = self.activate(i, k);
        self.before_attack = false;
        cast && self.replaced_attack(i, k)
    }
    /// The replacement ability took the attack. An attacking ability is the attack itself (true: it strikes
    /// now). Any other runs its clip in the attack's place, and the next attack waits for both the clip and
    /// the interval.
    fn replaced_attack(&mut self, i: usize, k: &SkillContent) -> bool {
        if k.attack.enabled {
            return !self.actors[i].in_skill_state();
        }
        let now = self.time();
        let a = &mut self.actors[i];
        let swing = k
            .cast
            .as_ref()
            .ok()
            .and_then(|c| c.hit.as_ref())
            .and_then(|h| h.swing(a.interval()))
            .unwrap_or(0.);
        a.start_attack_interval();
        if swing > a.attack_cooldown() {
            a.set_kit_cooldown(swing);
        }
        a.cast_timed = true;
        a.cast_seconds = swing;
        a.attack_state_until = now + f64::from(a.frame().wait(swing as f32)) * a.dt();
        false
    }
    /// The cast that precedes an attack for skills without a tick rule.
    fn about_to_attack(&mut self, i: usize, k: &SkillContent) -> bool {
        let now = self.time();
        if !self.actors[i].ready(k, now)
            || self.actors[i].skill_trigger(k).0 != SkillTrigger::Default
            || k.casts_on_tick() && self.cast_trigger_found(i, k).is_ok()
        {
            return false;
        }
        if k.trigger_allies {
            if !self.ally_trigger_satisfied(i, k) {
                return false;
            }
        } else {
            self.sync_range(i);
            if !self.default_condition(i, k, None) {
                return false;
            }
        }
        self.before_attack = true;
        let activated = self.activate(i, k);
        self.before_attack = false;
        activated
    }
    fn store_energy(&mut self, i: usize) {
        let actor = &mut self.actors[i];
        let c = actor.op.as_ref().unwrap();
        let stored = match c.store_energy {
            Some(store) => store(self, i),
            None => actor.unit_runtime_store(c.profile.stored_energy_cap),
        };
        if stored {
            let actor = &mut self.actors[i];
            actor.wait_for_attack(actor.attack_cooldown().max(actor.interval()));
        }
    }
    pub(super) fn ally_turn(&mut self, i: usize) {
        let c = self.actors[i].op.clone().unwrap();
        if let Some(k) = &c.skill {
            self.skill_tick(i, &c, k);
        }
        if !self.actors[i].alive {
            return;
        }
        if self.still_waiting(i) {
            self.actors[i].ready = true;
            return;
        }
        self.actors[i].target_wait = targeting::TargetWait::Awake;
        let stunned = self.actors[i].flag(Flag::Stun);
        // The cooldown continues during a stun.
        let casting = self.actors[i].attack_casting();
        let (ready, other_ready) = self.actors[i].advance_attacks(true);
        let a = &self.actors[i];
        if a.skill_hold.active() || a.cast_live || a.active && (a.windup_on || a.spell_pending) {
            self.advance_skill_hold(i, &c);
        }
        if !self.actors[i].held.is_empty() {
            self.enforce_capacity(i);
        }
        if self.actors[i].attack_casting() {
            self.finish_elapsed_attack(i);
        }
        let a = &mut self.actors[i];
        a.ready = ready || casting && !a.attack_casting();
        if stunned {
            // Stun or freeze interrupts the attack and runs its end
            // effects. The cooldown keeps its progress. When the
            // unit can attack again it starts a new attack sequence.
            self.cancel_windup(i);
            self.end_attack_cast(i);
            self.actors[i].attack_streak = None;
            return;
        }
        self.sync_range(i);
        // The SKILL state (the begin animation and the cast holding it) runs no normal attack. Entering it
        // cancels an attack already winding up; the interrupted attack's cooldown continues from its progress.
        if self.actors[i].in_skill_state() {
            self.interrupt_attack_for_skill(i);
            return;
        }
        let a = &self.actors[i];
        if a.cd_of_combat || !a.held.is_empty() {
            self.settle_combat(i, other_ready);
        }
        // Disarming a unit or disabling its attack interrupts an
        // unfinished strike. The cooldown retains its progress.
        let a = &self.actors[i];
        if (a.windup_on || a.cast_open.is_some() || a.attack_streak.is_some())
            && (a.flag(Flag::Disarm) || self.no_attack(i))
        {
            self.cancel_windup(i);
            self.end_attack_cast(i);
            self.actors[i].attack_streak = None;
        }
        if self.actors[i].windup_on && !self.windup_tick(i) {
            return;
        }
        // The next attack also waits for the current cast to finish: a faster cooldown cannot overlap
        // the next pre-delay with the remaining hits of this cast.
        if self.actors[i].cast_open == Some(self.actors[i].seq) {
            return;
        }
        if self.actors[i].last_round {
            return;
        }
        // A strike that found no target has just ended its cast.
        let a = &mut self.actors[i];
        a.ready |= casting && !a.attack_casting();
        if !a.attack_ready() || a.flag(Flag::Disarm) || self.no_attack(i) {
            return;
        }
        if self.actors[i].replacing
            && let Some(k) = &c.skill
            && !self.replacement_attack(i, k)
        {
            return;
        }
        if !self.unit_can_attack(i) {
            // ready with no valid target: back to idle, out of the attack state
            self.actors[i].attack_streak = None;
            if c.profile.stored_energy_cap > 0 {
                self.actors[i].had_target = Some(false);
                self.store_energy(i);
            }
            return;
        }
        // Only after the attack gate: even with an empty grid a ready unit
        // can spend its turn reloading. An ally cast, pursuit or a previous
        // commitment can still supply a target outside the current grid.
        let a = &self.actors[i];
        if a.commit.is_empty()
            && a.pursuit.is_none()
            && !c.skill.as_ref().is_some_and(|k| k.trigger_allies)
            && !self.heals(i)
            && self.empty_attack_grid(a, false)
        {
            if c.store_energy.is_none() && c.profile.stored_energy_cap == 0 {
                self.actors[i].target_wait = targeting::TargetWait::Grid(self.buff_seq.revision());
            }
            self.no_attack_target(i);
            return;
        }
        self.start_ready_attack(i, &c);
    }

    fn advance_skill_hold(&mut self, i: usize, c: &UnitContent) {
        // Losing the ability to cast interrupts the hold unless the opening delay is protected.
        let stopped = self.actors[i].cannot_use_abilities()
            && !(c
                .skill
                .as_ref()
                .and_then(|k| k.cast.as_ref().ok())
                .is_some_and(|cast| cast.uninterruptible)
                && self.actors[i].spell_pending);
        if (stopped || self.actors[i].flag(Flag::Disarm))
            && self.actors[i].active
            && (self.actors[i].windup_on || self.actors[i].spell_pending)
            && c.skill.as_ref().is_some_and(|k| k.replacement.is_some())
        {
            self.interrupt_attack_for_skill(i);
            self.finish_cast(i, super::skills::CastFinish::Interrupted);
            if self.actors[i].active {
                self.end_skill(i);
            }
        }
        if stopped {
            let switch = c
                .skill
                .as_ref()
                .and_then(|k| k.cast.as_ref().ok())
                .is_some_and(|cast| cast.switch);
            if switch && self.actors[i].cast_live && self.actors[i].in_skill_state() {
                self.finish_cast(i, super::skills::CastFinish::Interrupted);
            }
        }
        let hold = &mut self.actors[i].skill_hold;
        if hold.active() && (stopped || hold.advance_to(self.tick)) {
            *hold = CastPhase::default();
        }
    }

    fn settle_combat(&mut self, i: usize, other_ready: bool) {
        let combat = self.combat_attack(i).is_some();
        let a = &self.actors[i];
        if !combat && !a.cd_of_combat {
            return;
        }
        let engaged = combat && self.combat_target(i).is_some();
        if engaged == a.cd_of_combat {
            return;
        }
        if engaged {
            self.interrupt_attack_for_skill(i);
        } else if combat && a.attack_casting() {
            return;
        }
        let a = &mut self.actors[i];
        a.cd_of_combat = engaged;
        a.attack_streak = None;
        a.ready = other_ready;
        std::mem::swap(&mut a.cd, &mut a.other_cd);
    }

    fn no_attack_target(&mut self, i: usize) {
        self.actors[i].had_target = Some(false);
        self.actors[i].attack_streak = None;
        self.store_energy(i);
    }

    fn start_ready_attack(&mut self, i: usize, c: &UnitContent) {
        let (mut targets, mut melee) = self.target_selection(i);
        let ally_cast = match &c.skill {
            Some(k) if targets.is_empty() && k.trigger_allies => self.about_to_attack(i, k),
            _ => false,
        };
        if ally_cast {
            // the cast entered the SKILL state (activate): no attack now
            if self.actors[i].in_skill_state() {
                return;
            }
            if self.no_attack(i)
                || !self.actors[i].alive
                || !self.attack_allowed(i, AttackCheck::AfterSkill)
            {
                return;
            }
            (targets, melee) = self.target_selection(i);
        } else if targets.is_empty()
            && !self.actors[i].commit.is_empty()
            && !self.heals(i)
            && !c.profile.all_in_range
        {
            let aim = self.attack_aim(i);
            targets = self.actors[i]
                .commit
                .iter()
                .copied()
                .filter(|&j| {
                    self.can_target_enemy(j, aim) && self.attack_allowed(i, AttackCheck::Target(j))
                })
                .collect();
        }
        if targets.is_empty() {
            self.wait_for_patient(i);
            self.no_attack_target(i);
            return;
        }
        self.actors[i].had_target = Some(true);
        if let Some(k) = &c.skill {
            if self.about_to_attack(i, k) {
                if self.actors[i].in_skill_state()
                    || (k.replacement.is_some() && !self.replaced_attack(i, k))
                {
                    return;
                }
                if self.no_attack(i)
                    || !self.actors[i].alive
                    || !self.attack_allowed(i, AttackCheck::AfterSkill)
                {
                    return;
                }
                (targets, melee) = self.target_selection(i);
                if targets.is_empty() {
                    self.store_energy(i);
                    return;
                }
            }
        }
        let kind = if melee { AttackKind::Melee } else { AttackKind::Normal };
        if let Some(t) = self.windup_record(i, kind) {
            self.cast_windup(i, t, targets, melee);
        } else {
            self.on_ability_start(i);
            self.perform_ally_attack(i, targets, melee, false);
        }
    }
    /// Choose the attack record before running attack-start
    /// effects. Lock the targets and profile those effects
    /// leave for the strike. If no target remains, casting
    /// never starts and the cooldown stays available.
    fn cast_windup(
        &mut self,
        i: usize,
        t: simcore_model::wave_content::AttackTiming,
        mut targets: Vec<usize>,
        melee: bool,
    ) -> bool {
        // A timed attack uses the same ability until it finishes.
        if self.actors[i].cast_open == Some(self.actors[i].seq) {
            return false;
        }
        let mut prepared = self.prepare_ally_attack(i, &mut targets, melee);
        let mut t = t;
        if prepared.double
            && let Some(double) = self.windup_record(i, AttackKind::Double)
        {
            t = double;
        }
        if let Some((mode, gap, count)) = t.mode_volley
            && self.actors[i].attack_mode == mode
        {
            t.trigger_delta = Some((gap, count));
            prepared.profile.spell_targets = true;
        }
        // A spell that selects targets on release rolls its random target then.
        if !prepared.profile.spell_targets && !targets.is_empty() && self.actors[i].alive {
            self.select_attack_targets(i, &mut targets);
        }
        if targets.is_empty() || !self.actors[i].alive {
            return false;
        }
        self.start_windup(i, t, targets, melee, WindupAction::Strike(prepared));
        true
    }
    /// The attack of the state unit `i` is in: its skill's when that replaces the normal attack (with the
    /// skill's id), else the default one. The timing is None in a state that has no attack; the whole is None
    /// for a unit built without records.
    #[allow(clippy::type_complexity)]
    pub(super) fn attack_state(
        &self,
        i: usize,
    ) -> Option<(Option<&str>, Option<&simcore_model::wave_content::AttackTiming>)> {
        let (skill, attack, combat) = self.attack_records(i)?;
        Some((skill, combat.filter(|_| self.actors[i].cd_of_combat).or(attack)))
    }
    pub(super) fn combat_attack(&self, i: usize) -> Option<&simcore_model::wave_content::AttackTiming> {
        self.attack_records(i)?.2
    }
    #[allow(clippy::type_complexity)]
    fn attack_records(
        &self,
        i: usize,
    ) -> Option<(
        Option<&str>,
        Option<&simcore_model::wave_content::AttackTiming>,
        Option<&simcore_model::wave_content::AttackTiming>,
    )> {
        let a = &self.actors[i];
        let c = a.op.as_ref()?;
        let w = c.attack_windup.as_ref()?;
        let skill = c
            .skill
            .as_ref()
            .filter(|k| {
                a.uses_skill_attack(k) && c.skill_attack_mode.is_none_or(|active| active(a))
            })
            .and_then(|k| w.skills.iter().find(|(id, _)| *id == k.id));
        if let Some((id, t)) = skill {
            return Some((Some(id), t.as_ref(), w.skill_combat.as_ref()));
        }
        fn of(rows: &[(usize, simcore_model::wave_content::AttackTiming)], mode: usize)
            -> Option<&simcore_model::wave_content::AttackTiming> {
            rows.iter().find(|(m, _)| *m == mode).map(|(_, t)| t)
        }
        Some(match of(&w.modes, a.attack_mode) {
            Some(t) => (None, Some(t), of(&w.mode_combat, a.attack_mode)),
            None => (None, w.default.as_ref(), w.combat.as_ref()),
        })
    }
    /// Select attack timing by state and facing. An attack missing from the current state raises a battle error.
    fn windup_record(
        &mut self,
        i: usize,
        kind: AttackKind,
    ) -> Option<simcore_model::wave_content::AttackTiming> {
        let (skill, t) = self.attack_state(i)?;
        let a = &self.actors[i];
        let c = a.op.as_ref()?;
        let w = c.attack_windup.as_ref()?;
        let other = match kind {
            AttackKind::Heal => w.skill_heal.as_ref().filter(|_| skill.is_some()),
            AttackKind::Owner => w.skill_owner.as_ref().filter(|_| skill.is_some()),
            AttackKind::Melee => w.melee.as_ref().filter(|_| skill.is_none()),
            AttackKind::Double => skill.map_or(w.double.as_ref(), |_| w.skill_double.as_ref()),
            AttackKind::Normal => None,
        };
        let Some(t) = other.or(t) else {
            let state = skill.unwrap_or("its default mode");
            let reason = format!("{} attacks without an attack timing in {state}", c.id);
            self.fault.get_or_insert(reason);
            return None;
        };
        // Only the first attack of a stay in the attack state plays the begin animation.
        let t = t.facing(&a.dir);
        let clip = match skill {
            Some(id) => self.full_charge_clip(i, id),
            // The mode of the stored charges holds for an attack that the skill does not replace (silenced), too.
            None => (c.skill.as_ref())
                .filter(|k| k.charges > 1 && a.charges >= k.charges)
                .and_then(|k| simcore_model::skill_cast_state::full_charge_clip(&k.id)),
        };
        let t = clip.map_or(t, |clip| t.with_clip(clip));
        if let Some(reload) = t.reload
            && c.after_reload.is_some_and(|reloaded| reloaded(a.content()))
        {
            return Some(simcore_model::wave_content::AttackTiming {
                three: Some(reload),
                ..t
            });
        }
        Some(if a.attack_streak == Some(a.seq) {
            t.continued()
        } else {
            t
        })
    }
    /// Run an owner action with the attack's timing and interruption rules, but without a strike,
    /// attack procs or a damage target.
    pub fn begin_owner_action(&mut self, i: usize, release: fn(&mut Battle, usize)) {
        let a = &self.actors[i];
        if a.in_skill_state() || a.windup_on || a.cast_open.is_some() || self.no_attack(i) {
            return;
        }
        if let Some(t) = self.windup_record(i, AttackKind::Owner) {
            self.start_windup(i, t, Vec::new(), false, WindupAction::Owner(release));
        }
    }
    /// A closing mode plays the skill's attack clip after the skill buff has ended.
    pub fn begin_finishing_action(&mut self, i: usize, release: fn(&mut Battle, usize)) {
        let a = &self.actors[i];
        let Some(c) = a.op.as_ref() else { return };
        let Some(k) = c.skill.as_ref() else { return };
        let Some(t) = c.attack_windup.as_ref()
            .and_then(|w| w.skills.iter().find(|(id, _)| *id == k.id))
            .and_then(|(_, t)| *t)
        else { return };
        let t = t.facing(&a.dir);
        self.start_windup(i, t, Vec::new(), false, WindupAction::Owner(release));
    }

    /// Seconds from the spell of the attack under way to the event the action on the unit itself waits for, when
    /// both are played by one clip.
    pub fn owner_action_after_strike(&mut self, i: usize) -> f64 {
        let frame = self.frame();
        let (iv, slow) = (self.actors[i].interval(), self.actors[i].slow_down());
        let mut ticks = |kind| {
            self.windup_record(i, kind)
                .map_or(0, |t| t.strike_ticks(frame, iv, slow))
        };
        f64::from(ticks(AttackKind::Owner).saturating_sub(ticks(AttackKind::Normal))) * self.dt()
    }

    /// Lock the targets and start the full attack cooldown when
    /// the cast begins. Deal the hit later at its strike time.
    fn start_windup(
        &mut self,
        i: usize,
        t: simcore_model::wave_content::AttackTiming,
        targets: Vec<usize>,
        melee: bool,
        mut action: WindupAction,
    ) {
        let frame = self.frame();
        let t = if t.pick[0].is_some() {
            t.picked(self.rng.draw())
        } else {
            t.on_channel(frame, self.tick - self.actors[i].skill_tick)
        };
        let (iv, slow) = (self.actors[i].interval(), self.actors[i].slow_down());
        let ticks = t.strike_ticks(frame, iv, slow);
        let cast_ticks = t.cast_ticks(frame, iv, slow);
        let follow = t.follow_ticks(frame, iv, slow);
        if let WindupAction::Strike(prepared) = &mut action {
            prepared.follow = follow;
        }
        let now = self.time();
        let tick = self.tick;
        let locked = self.lock(&targets);
        let a = &mut self.actors[i];
        a.wait_for_attack(a.attack_cooldown().max(iv));
        a.cd.period = iv;
        a.cast_timed = !t.group;
        a.shot_wait = t.shot_wait;
        a.cast_seconds = t.swing(iv, slow).1;
        a.strike_tick = tick + ticks;
        a.attack_state_until = now + f64::from(cast_ticks) * frame.seconds;
        a.swing = SwingTargets { targets: locked, missed: false };
        a.swinging = true;
        let three = t
            .three_playback(frame, iv)
            .map(|(fb, speed, timeout)| ThreePlayback {
                timing: t,
                cast_tick: tick,
                iv,
                fb,
                timeout,
                speed,
                anim: 0.,
                anim_tick: tick + fb,
            });
        let w = Windup {
            melee,
            action,
            interrupt: t.interrupt,
            no_target: t.no_target,
            seq: a.seq,
            select: t.select,
            aim: t.aim,
            three,
        };
        a.cast_open = Some(a.seq);
        a.attack_streak = Some(a.seq);
        self.set_windup(i, Some(w));
        self.on_ability_start(i);
        if ticks == 0 {
            self.windup_tick(i);
        }
    }
    /// A wind-up under way: true once it is over (struck, or ended without a target), false while it runs on.
    fn windup_tick(&mut self, i: usize) -> bool {
        let Some(w) = self.windups[i].as_ref() else { return true };
        if w.seq != self.actors[i].seq || !self.actors[i].alive {
            self.cancel_windup(i);
            return true;
        }
        let lost = w.interrupt && !self.actors[i].swing.targets.iter().any(|&target| self.stands(target));
        // Recalculate a three-part wind-up when its interval changes.
        if let Some(p) = w.three
            && (self.actors[i].interval() - p.iv).abs() > 1e-12
        {
            self.three_rescale(i, p);
        }
        if !lost && self.tick < self.actors[i].strike_tick {
            return false;
        }
        // The attack state lasts until the cast ends. Surviving targets keep their order.
        let w = self.windups[i].expect("active wind-up");
        self.set_windup(i, None);
        let a = &mut self.actors[i];
        a.swinging = false;
        let mut prepared = match w.action {
            WindupAction::Strike(prepared) => prepared,
            WindupAction::Owner(release) => {
                release(self, i);
                return true;
            }
        };
        let mut live = std::mem::take(&mut a.swing.targets);
        let input = live.first().copied();
        live.retain(|&target| self.stands(target));
        let live: Vec<_> = live.into_iter().map(|(j, _)| j).collect();
        // Keep surviving locked targets in mode zero. Modes
        // one and three select again before impact. Mode
        // two selects again only when all locked targets
        // died. If no target remains, clear the cooldown.
        let targets =
            if lost || !(w.select == 1 || w.select == 3 || (w.select == 2 && live.is_empty())) {
                live
            } else {
                if w.select == 1 && matches!(w.aim, Retarget::Search | Retarget::Keep) {
                    prepared.reselect = Some((w.aim, input));
                }
                let t = self.retarget(i, w.aim, input);
                if t.is_empty() {
                    prepared.point = self.input_point(w.aim, input, prepared.profile.splash_radius);
                }
                t
            };
        let spell_less = targets.is_empty() && prepared.point.is_none();
        if (lost || spell_less)
            && self.actors[i].active
            && let Some(k) = self.actors[i].op.as_ref().and_then(|c| c.skill.as_ref())
            && k.replacement.is_some()
        {
            if lost
                || k.cast.as_ref().is_ok_and(|cast| {
                    cast.targets != simcore_model::unit_content::SpellTargets::AtStart
                        && !cast.allow_no_target
                })
            {
                self.replacement_found_no_target(i);
                self.end_attack_cast(i);
            }
            if self.actors[i].active {
                self.end_skill(i);
            }
            return true;
        }
        if spell_less && !lost && w.no_target {
            self.heal_volley_without_first(i, prepared);
            return true;
        }
        if lost
            || spell_less
            || !self.ally_attack_with(i, targets, w.melee, false, None, Some(prepared))
        {
            self.actors[i].cd.wait = Deadline::default();
            self.actors[i].attack_state_until = f64::NEG_INFINITY;
            // the target is gone: the cast ends here
            self.end_attack_cast(i);
        }
        true
    }
    fn retarget(&mut self, i: usize, aim: Retarget, input: Option<(usize, u32)>) -> Vec<usize> {
        let input = input.filter(|&t| self.stands(t)).map(|(j, _)| j);
        if !matches!(aim, Retarget::Search | Retarget::Keep) {
            return input.into_iter().collect();
        }
        let (mut targets, _) = self.target_selection(i);
        targets.retain(|&j| self.actors[j].alive);
        if !targets.is_empty() {
            self.select_attack_targets(i, &mut targets);
        }
        if aim == Retarget::Keep {
            keep_input(&mut targets, input);
        }
        targets
    }
    /// Where the spell goes off when its input target is gone, if it still does.
    fn input_point(&self, aim: Retarget, input: Option<(usize, u32)>, radius: f64) -> Option<(f64, f64)> {
        let (j, deployment) = input?;
        let point = Some(&self.actors[j]).filter(|a| a.seq == deployment)?.position();
        match aim {
            Retarget::Point => Some(point),
            Retarget::Around => (!self.foes_in_collider_radius(point, radius).is_empty()).then_some(point),
            _ => None,
        }
    }
    /// The engine selected an operator's attack targets (the cast, a strike's reselect): the target-choosing kits' hook
    /// on them; the living ones stay.
    pub(super) fn select_attack_targets(&mut self, i: usize, targets: &mut Vec<usize>) {
        self.on_select_attack_targets(i, targets);
        targets.retain(|&j| self.actors[j].alive);
    }
    /// Switching mode drops the previous attack and starts the new one afresh. Projectiles already
    /// in flight are independent of the interrupted wind-up.
    pub fn switch_attack_mode(&mut self, i: usize, mode: usize) {
        let a = &self.actors[i];
        let modes =
            simcore_model::skill_cast_state::attack_modes(a.character_id().unwrap_or_default());
        if a.attack_mode == mode || mode >= modes.len() {
            return;
        }
        let interrupt = modes.get(a.attack_mode) == Some(&Some(true));
        let blocked = modes[mode].is_none() || simcore_model::skill_cast_state::never_trigger(
            a.character_id().unwrap_or_default(), mode,
        );
        self.actors[i].detach_mode_auras();
        self.actors[i].attack_mode = mode;
        self.actors[i].buff_seq.bump(false);
        self.actors[i].mode_blocks_attack = blocked;
        if interrupt {
            self.interrupt_attack_for_skill(i);
        } else {
            // A mode that is not interrupted still loses its wind-up, but without an interruption event.
            self.cancel_windup(i);
            let a = &mut self.actors[i];
            a.cast_open = None;
            a.cast_timed = false;
            a.attack_state_until = f64::NEG_INFINITY;
            a.attack_streak = None;
        }
        let a = &mut self.actors[i];
        a.other_cd = Cooldown::default();
        if modes[mode].is_some() {
            a.reset_attack_cooldown();
        }
    }

    /// Interrupt an attack already in wind-up and
    /// restart its cooldown at the full interval.
    pub fn interrupt_attack(&mut self, i: usize) {
        self.cancel_windup(i);
        self.end_attack_cast(i);
        self.actors[i].start_attack_interval();
    }
    fn finish_elapsed_attack(&mut self, i: usize) {
        // The attack ends once its recovery after the strike finishes.
        if self.actors[i].cast_open.is_some()
            && !self.actors[i].windup_on
            && self.time() >= self.actors[i].attack_state_until - 1e-9
            && !self.last_round_flying(i)
            && !(self.actors[i].shot_wait != ShotWait::No && self.shots.iter().any(|p| self.shot_of_cast(i, p)))
        {
            self.end_attack_cast(i);
        }
        let a = &self.actors[i];
        if a.cast_timed && a.cast_open.is_none() && self.time() >= a.attack_state_until - 1e-9 {
            self.actors[i].end_cast_cooldown();
        }
    }

    /// When the kit chooses an alternative target, use the unit's
    /// normal attack timing. With a timed attack, start the cooldown
    /// on cast and resolve the strike after wind-up. Otherwise strike
    /// immediately and restart the interval. This applies to allied
    /// targets as well as enemies. Return false if no attack took place.
    pub fn begin_attack(&mut self, i: usize, targets: &[usize]) -> bool {
        if targets.is_empty()
            || !self
                .actors
                .get(i)
                .is_some_and(|a| a.alive && a.op.is_some())
        {
            return false;
        }
        self.finish_elapsed_attack(i);
        let kind = if self.actors[targets[0]].is_enemy() { AttackKind::Normal } else { AttackKind::Heal };
        if let Some(t) = self.windup_record(i, kind) {
            return self.cast_windup(i, t, targets.to_vec(), false);
        }
        if self.actors[i].cast_open == Some(self.actors[i].seq) {
            return false;
        }
        let ok = self.force_attack(i, Some(targets), false);
        if ok {
            self.actors[i].start_attack_interval();
            self.on_attack_end(i);
        }
        ok
    }
    /// Set or clear an operator's wind-up (the table grows on the first one set at that index).
    pub(crate) fn set_windup(&mut self, i: usize, w: Option<Windup>) {
        if self.windups.len() <= i {
            if w.is_none() {
                self.actors[i].windup_on = false;
                return;
            }
            self.windups.resize(i + 1, None);
        }
        self.windups[i] = w;
        self.actors[i].windup_on = w.is_some();
    }
    /// Interrupt the normal attack because a skill puts the operator in its skill state. The wind-up is
    /// dropped, the attack-end effects run, the cooldown keeps its progress and the next attack starts a
    /// new sequence.
    pub(crate) fn interrupt_attack_for_skill(&mut self, i: usize) {
        self.cancel_windup(i);
        self.end_attack_cast(i);
        self.actors[i].attack_streak = None;
    }
    pub(crate) fn cancel_windup(&mut self, i: usize) {
        if self.actors[i].windup_on {
            self.set_windup(i, None);
            let a = &mut self.actors[i];
            a.swinging = false;
            a.swing = SwingTargets::default();
            a.attack_state_until = f64::NEG_INFINITY;
        }
    }
    pub(super) fn perform_ally_attack(
        &mut self,
        i: usize,
        mut targets: Vec<usize>,
        melee: bool,
        preselected: bool,
    ) {
        self.end_attack_cast(i);
        // A locked spell already ran the targeting hook. Build its damage
        // profile now, without letting the immediate attack choose again.
        let prepared = preselected.then(|| self.prepare_ally_attack(i, &mut targets, melee));
        let struck = self.ally_attack_with(i, targets, melee, false, None, prepared);
        let a = &mut self.actors[i];
        a.wait_for_attack(a.attack_cooldown().max(a.interval()));
        // no wind-up: the cast ends on the strike's tick
        if struck {
            self.on_attack_end(i);
        }
    }
    /// A segment that has yet to start uses the new attack
    /// speed. An active segment can slow immediately
    /// when configured to do so. The opening delay and
    /// timeout stay in place.
    fn three_rescale(&mut self, i: usize, mut p: ThreePlayback) {
        let frame = self.frame();
        let iv = self.actors[i].interval();
        let now = self.tick;
        let Some((_, speed, _)) = p.timing.three_playback(frame, iv) else {
            return;
        };
        let start = p.cast_tick + p.fb;
        p.iv = iv;
        if let Some(event) = p.timing.event.map(|e| e as f32) {
            let strike = if now < start {
                p.speed = speed;
                Some(start + simcore_model::wave_content::event_steps_from(frame, event, 0., speed))
            } else if speed < p.speed && p.timing.three.is_some_and(|t| t.fix_slow) {
                p.anim = simcore_model::wave_content::advance_animation(
                    frame,
                    p.anim,
                    p.speed,
                    now.saturating_sub(p.anim_tick),
                );
                p.anim_tick = now;
                p.speed = speed;
                Some(
                    now + simcore_model::wave_content::event_steps_from(
                        frame, event, p.anim, speed,
                    ),
                )
            } else {
                None
            };
            if let Some(strike) = strike {
                let strike = strike.min(p.cast_tick + p.timeout);
                let end = self.time() + f64::from(strike.saturating_sub(now)) * frame.seconds;
                let a = &mut self.actors[i];
                a.strike_tick = strike;
                a.attack_state_until = a.attack_state_until.max(end);
            }
        }
        if let Some(Some(w)) = self.windups.get_mut(i) {
            w.three = Some(p);
        }
    }
    /// An interrupted attack also triggers attack-end effects, unless the
    /// unit died or left the field during the cast.
    fn end_attack_cast(&mut self, i: usize) {
        let dt = self.dt();
        if let Some(seq) = self.actors[i].cast_open.take() {
            if self.actors[i].shot_wait == ShotWait::Clear {
                let mut shots = std::mem::take(&mut self.shots);
                shots.retain(|p| !self.shot_of_cast(i, p));
                self.shots = shots;
            }
            // the cast is over: so is the attack state, the rest after the strike included (an interruption then)
            self.actors[i].attack_state_until = f64::NEG_INFINITY;
            self.actors[i].end_cast_cooldown();
            if self.actors[i].last_round {
                self.actors[i].set_skill_time_left(Some(dt));
            }
            if seq == self.actors[i].seq && self.actors[i].alive {
                self.on_attack_end(i);
            }
        }
    }

    /// A skill without rounds ends only with the attack that spent the last one, an interruption included. The time the
    /// skill still has after its last round, None inside for as long as the attack goes on; None when it ends with the
    /// round. The skill sees the attack over on its next tick.
    fn last_round_tail(
        &mut self,
        i: usize,
        k: &SkillContent,
        kind: AttackKind,
        forced: bool,
    ) -> Option<Option<f64>> {
        let frame = self.frame();
        let a = &self.actors[i];
        if k.ends_with_last_round || !forced && a.cast_open != Some(a.seq) {
            return None;
        }
        if k.ends_on_landing {
            return Some(None);
        }
        let (iv, slow) = (a.interval(), a.slow_down());
        let t = self.windup_record(i, kind)?;
        let end = if let Some(at) = k.attack_finished_at {
            simcore_model::wave_content::AttackTiming {
                event: Some(at),
                ..t
            }
            .strike_ticks(frame, iv, slow)
        } else if forced {
            // it has no cast of its own whose end would come
            frame.wait(t.swing(iv, slow).1 as f32)
        } else {
            return Some(None);
        };
        Some(Some(
            f64::from(end.saturating_sub(t.strike_ticks(frame, iv, slow)) + 1) * self.dt(),
        ))
    }

    /// `shot` comes from the attack unit `i` made last.
    fn shot_of_cast(&self, i: usize, shot: &Shot) -> bool {
        let a = &self.actors[i];
        shot.a == i
            && matches!(&shot.impact, ShotImpact::Attack { damage, .. }
                if damage.impact.source_attack() == Some(a.attacks)
                    && damage.impact.launch.is_some() && damage.impact.attack().deployment == a.seq)
    }

    pub fn on_shot_hit(&mut self, i: usize, target: usize, action: impl FnOnce(&mut Battle, Landing) + 'static) {
        let slot = self.shots.iter().rposition(|p| {
            p.target == Some(target) && self.shot_of_cast(i, p)
                && matches!(p.impact, ShotImpact::Attack { on_hit: None, .. })
        });
        if let Some(k) = slot && let ShotImpact::Attack { on_hit, .. } = &mut self.shots[k].impact {
            *on_hit = Some(Box::new(action));
        }
    }

    /// Wait for the final projectile even after the attack clip ends.
    fn last_round_flying(&self, i: usize) -> bool {
        self.actors[i].last_round
            && self.actors[i].skill_definition().is_some_and(|k| k.ends_on_landing)
            && self.shots.iter().any(|p| p.a == i && matches!(p.impact, ShotImpact::Attack { .. }))
    }

    /// The cast that spent the last round ends `frames` from now, and the skill on its next tick. For rounds a unit
    /// fires outside its attack cycle; the clock starts with the next frame, wherever in this one the round went.
    pub fn close_after_last_round(&mut self, i: usize, frames: u32) {
        let dt = self.dt();
        let tick = self.tick;
        let a = &mut self.actors[i];
        if a.active {
            a.last_round = true;
            a.closing_from = tick;
            a.set_skill_time_left(Some(f64::from(frames + 1) * dt));
        }
    }

    /// Rounds taken from the magazine directly wait for no cast. The
    /// skill ends on its next tick, this frame's if that is still to come.
    pub fn drain_skill_ammo(&mut self, i: usize, count: usize) {
        let dt = self.dt();
        if self.spend_skill_ammo(i, count, None) && self.actors[i].active {
            let a = &mut self.actors[i];
            a.last_round = true;
            a.set_skill_time_left(Some(dt));
        }
    }

    /// Attack at once: no cooldown check or restart, normal events and optional ammo consumption.
    pub fn force_attack(&mut self, i: usize, targets: Option<&[usize]>, no_ammo: bool) -> bool {
        if !self
            .actors
            .get(i)
            .is_some_and(|a| a.alive && a.op.is_some())
        {
            return false;
        }
        let (targets, melee) =
            targets.map_or_else(|| self.target_selection(i), |v| (v.to_vec(), false));
        if targets.is_empty() {
            return false;
        }
        self.on_ability_start(i);
        self.ally_attack(i, targets, melee, no_ammo, None)
    }

    pub(super) fn ally_attack(
        &mut self,
        i: usize,
        targets: Vec<usize>,
        melee: bool,
        no_ammo: bool,
        recovery: Option<(f64, f64)>,
    ) -> bool {
        self.ally_attack_with(i, targets, melee, no_ammo, recovery, None)
    }
    /// A heal reaches target `j` (as the attack strikes, or when its projectile arrives: heal_flight).
    /// While an attack's heal lands, whether the skill sent it: a heal shot flies after a one-shot skill has ended,
    /// and what the skill gives the heal is fixed as it leaves.
    pub fn heal_shot_is_skill(&self) -> Option<bool> {
        self.heal_shot_skill
    }
    fn heal_volley_without_first(&mut self, i: usize, prepared: PreparedAttack) {
        let PreparedAttack { follow, profile, is_skill, skill_live, .. } = prepared;
        if profile.damage != DamageType::Heal || follow.delay(1) == 0 {
            return;
        }
        self.actors[i].attacks += 1;
        let skill = self.actors[i].op.as_ref().and_then(|c| c.skill.as_ref()).filter(|_| skill_live);
        let shot = HealShot {
            scale: profile.attack_scale * profile.heal_scale,
            element_ratio: profile.element_heal_ratio,
            is_skill,
            first: false,
            sp: skill.map(|k| k.attack.heal_hit_sp),
            recovery: None,
            launch: (self.actors[i].seq, self.actors[i].s.atk),
        };
        let count = 1 + (1..).take_while(|&n| follow.delay(n) > 0).count();
        self.repeat_heal(i, None, shot, count, follow.delay(1));
    }

    // Each pulse prefers an injured ally yet to be healed by this cast.
    fn repeat_heal(&mut self, i: usize, first: Option<usize>, mut shot: HealShot, count: usize, gap: u32) {
        let (deployment, attack) = (self.actors[i].seq, self.actors[i].attacks);
        let mode = self.actors[i].attack_mode;
        let mut healed: Vec<_> = first.into_iter().collect();
        let mut remaining = count.saturating_sub(1);
        shot.first = false;
        self.schedule_periodic(Cadence::delayed(f64::from(gap) * self.dt()), Some(i), move |b| {
            let a = &b.actors[i];
            if remaining == 0
                || !a.alive
                || a.seq != deployment
                || a.attack_mode != mode
                || a.attacks != attack
                || a.cast_open != Some(deployment)
                || a.cannot_use_abilities()
            {
                return false;
            }
            if !b.no_attack(i) {
                let (filter, candidates) = b.heal_candidates(i, false);
                let choice = candidates.min_by(|&j, &k| {
                    healed
                        .contains(&j)
                        .cmp(&healed.contains(&k))
                        .then_with(|| b.heal_order(filter, j, k))
                });
                if let Some(j) = choice {
                    healed.push(j);
                    b.land_heal(i, j, shot);
                }
            }
            remaining -= 1;
            remaining != 0
        });
    }

    fn land_heal(&mut self, i: usize, j: usize, shot: HealShot) {
        if !self.actors[j].alive {
            return;
        }
        let Some(c) = self.actors[i].op.clone() else {
            return;
        };
        let p = &c.profile;
        if !self.stands((i, shot.launch.0)) {
            // After the healer leaves, use launch ATK without talent bonuses.
            if shot.element_ratio != 0. {
                self.heal_element(j, shot.launch.1 * shot.element_ratio, None);
            }
            self.heal_with_options(None, j, shot.launch.1 * shot.scale, HealOptions { self_heal: false, ..HealOptions::SELF });
            return;
        }
        let amt = self.actors[i].s.atk * shot.scale;
        if shot.element_ratio != 0. {
            self.heal_element(j, self.actors[i].s.atk * shot.element_ratio, None);
        }
        let outer = self.heal_shot_skill.replace(shot.is_skill);
        if p.heal_chain.is_some() {
            if let Some((duration, scale)) = shot.recovery {
                let base = amt * self.actors[i].mul(Attr::AtkScaleMul);
                let healed = self.heal_sequence(i, j, base, true);
                for &target in &healed {
                    self.recovery_camouflage(i, target, duration);
                }
                self.recovery_over_time(i, healed, duration, scale);
            } else {
                self.heal_sequence(i, j, amt, false);
            }
        } else {
            self.heal(i, j, amt, false);
        }
        self.heal_shot_skill = outer;
        self.on_attack_heal(i, j, shot.is_skill, amt, shot.first);
        if let Some(sp) = shot.sp {
            self.gain_skill_points(j, sp, SpSource::Talent, SpGainOptions::default());
        }
    }
    fn attack_projectile(&self, i: usize, own: Option<Projectile>, melee: bool) -> Projectile {
        let fallback = self.actors[i].op.as_ref().map_or(Projectile::None, |c| c.profile.projectile);
        if melee || fallback == Projectile::Boomerang {
            return own.unwrap_or(fallback);
        }
        own.or_else(|| self.attack_state(i)?.1?.projectile).unwrap_or(fallback)
    }
    /// The operator attack's profile and the attack hooks (`on_before_attack`) on TARGETS, which keep the living ones.
    fn prepare_ally_attack(
        &mut self,
        i: usize,
        targets: &mut Vec<usize>,
        melee: bool,
    ) -> PreparedAttack {
        let c = self.actors[i].op.clone().unwrap();
        let p = &c.profile;
        let sk = c
            .skill
            .as_ref()
            .filter(|k| self.actors[i].uses_skill_attack(k));
        let at = sk.map(|k| &k.attack);
        let impacts = [self.unit_impact(i, 0), self.unit_impact(i, 1)];
        let is_skill = impacts[0].is_skill();
        // The chance to strike twice is taken as the attack starts: the double attack plays its own clip.
        let double = (p.two_hit_chance > 0.).then(|| self.rng.draw() < p.two_hit_chance);
        let kit_chance = c.double_attack_chance.map_or(0., |chance| chance(&self.actors[i]));
        self.actors[i].double_attack =
            double == Some(true) || kit_chance > 0. && self.rng.draw() < kit_chance;
        let projectile = self.attack_projectile(i, at.and_then(|a| a.projectile), melee);
        let mut profile = StrikeProfile {
            damage: at.and_then(|a| a.damage).unwrap_or(p.damage),
            attack_scale: at.and_then(|a| a.attack_scale).unwrap_or(1.),
            heal_scale: at.and_then(|a| a.heal_scale).unwrap_or(1.),
            element_heal_ratio: p.element_heal_ratio,
            // Values a skill override does not set fall back to the base attack.
            hits: match double {
                Some(double) => 1 + usize::from(double),
                None => at.and_then(|a| a.hits).unwrap_or_else(|| {
                    c.attack_hit_count
                        .filter(|_| is_skill)
                        .map_or(p.hits, |count| count(self.actors[i].content(), p.hits))
                }),
            },
            projectile,
            ranged: !melee && (p.attack == "ranged" || matches!(projectile, Projectile::Thrown(_))),
            splash_radius: if melee && !at.is_some_and(|attack| attack.fortress_melee_splash) {
                0.
            } else {
                impacts[0].splash
            },
            priority: sk.and_then(|s| s.target_priority).or(p.priority),
            max_targets: sk.and_then(|s| s.max_targets).unwrap_or(p.max_targets),
            defer_hit: false,
            preserve_ammo: false,
            spell_targets: false,
            bonus_arts_scale: 0.,
        };
        self.on_before_attack(i, targets, is_skill, &mut profile);
        targets.retain(|&j| self.actors[j].alive);
        PreparedAttack {
            follow: Default::default(),
            profile,
            impacts,
            is_skill,
            skill_live: sk.is_some(),
            double: self.actors[i].double_attack,
            point: None,
            reselect: None,
        }
    }
    fn forced_volley(&self, i: usize) -> simcore_model::wave_content::FollowTiming {
        let frame = self.frame();
        let a = &self.actors[i];
        self.attack_state(i)
            .and_then(|(_, t)| t)
            .filter(|t| t.whole_interval && t.trigger_delta.is_some())
            .map_or_else(Default::default, |t| {
                t.follow_ticks(frame, a.interval(), a.slow_down())
            })
    }
    pub(super) fn ally_attack_with(
        &mut self,
        i: usize,
        mut targets: Vec<usize>,
        melee: bool,
        no_ammo: bool,
        recovery: Option<(f64, f64)>,
        prepared: Option<PreparedAttack>,
    ) -> bool {
        let immediate = prepared.is_none();
        let PreparedAttack {
            follow,
            profile,
            impacts,
            is_skill,
            skill_live,
            point,
            reselect,
            ..
        } = match prepared {
            Some(prepared) => prepared,
            None => PreparedAttack {
                follow: self.forced_volley(i),
                ..self.prepare_ally_attack(i, &mut targets, melee)
            },
        };
        // an immediate strike is its own cast: the target-choosing hook runs on it too (as cast_windup does)
        if immediate && !targets.is_empty() && self.actors[i].alive {
            self.select_attack_targets(i, &mut targets);
        }
        targets.retain(|&j| self.actors[j].alive);
        if targets.is_empty() && point.is_none() || !self.actors[i].alive {
            return false;
        }
        let c = self.actors[i].op.clone().unwrap();
        let p = &c.profile;
        let follow = match follow {
            FollowTiming::Single
                if profile.hits > 1
                    && self.actors[i].is_operator()
                    && profile.damage != DamageType::Heal
                    && !profile.spell_targets =>
            {
                FollowTiming::Interval { gap: 1, count: profile.hits - 1 }
            }
            told => told,
        };
        let at = c.skill.as_ref().filter(|_| skill_live).map(|k| &k.attack);
        self.actors[i].last_attack_at = self.time();
        let kind = profile.damage;
        let scale = profile.attack_scale;
        let energy = if kind == DamageType::Heal {
            0
        } else {
            self.unit_release_energy(i)
        };
        self.actors[i].attacks += 1;
        let volley = self.actors[i].attacks;
        self.unit_dispatch_released_funnel(i, targets.first().copied());
        // A multi-hit heal selects one recipient per pulse.
        // Keep the candidate limit but commit only the first.
        let repeated_heal = kind == DamageType::Heal && follow.delay(1) > 0;
        if repeated_heal {
            targets.truncate(1);
        }
        let cast = self.released_attack(i, false);
        let shaped = |index: usize| {
            let mut impact = impacts[index.min(1)];
            impact.cast = Some(cast);
            impact.splash = profile.splash_radius;
            // The splash follows the live profile unless a listener changed its radius.
            impact.live_splash = !is_skill && !melee && impact.splash == p.splash_radius;
            impact.bonus_arts_scale = profile.bonus_arts_scale;
            impact.energy = if index == 0 { energy } else { 0 };
            impact
        };
        if let Some(point) = point.filter(|_| targets.is_empty() && !profile.defer_hit) {
            let damage = FlyingAttack { kind, scale, hits: 1, impact: shaped(0) };
            match profile.projectile.throw().filter(|_| profile.ranged) {
                Some(throw) => self.launch_attack(i, None, point, throw, damage),
                None => damage.hit(self, i, None, point, None),
            }
        }
        let throw = profile.projectile.throw().filter(|_| profile.ranged);
        let mut opening = profile.hits;
        if !profile.defer_hit && !profile.spell_targets && kind != DamageType::Heal
            && profile.projectile != Projectile::Boomerang && !targets.is_empty()
        {
            for n in 1..profile.hits {
                let frames = follow.delay(n);
                if frames == 0 {
                    continue;
                }
                opening -= 1;
                let a = &self.actors[i];
                let (owner, mode, casting) = (a.seq, a.attack_mode, a.cast_open.is_some());
                let aim = match reselect {
                    Some((aim, input)) => SpellTargets::Select(aim, input),
                    None => SpellTargets::Locked(self.lock(&targets)),
                };
                let shots = [shaped(0), shaped(1)];
                self.after_effect(f64::from(frames) * self.dt(), false, move |b| {
                    let a = &b.actors[i];
                    if !a.alive || a.seq != owner || a.attack_mode != mode || a.attacks != volley
                        || (casting && a.cast_open != Some(owner)) || a.cannot_use_abilities()
                    {
                        return;
                    }
                    let group = match aim {
                        SpellTargets::Locked(group) => group,
                        SpellTargets::Select(aim, input) => {
                            let selected = b.retarget(i, aim, input);
                            b.lock(&selected)
                        }
                    };
                    for (index, target) in group.into_iter().enumerate() {
                        if !b.stands(target) {
                            continue;
                        }
                        let j = target.0;
                        let mut impact = shots[index.min(1)];
                        impact.strike = n;
                        if let Some(throw) = throw.filter(|_| b.actors[j].is_enemy() || b.is_registered_ally_target(j)) {
                            b.launch(i, j, throw, scale, kind, 1, impact);
                        } else {
                            let last = n + 1 == profile.hits;
                            b.strike(i, j, kind, scale, 1, impact, Contact::Later { last });
                        }
                    }
                });
            }
        }
        for (index, &j) in targets.iter().enumerate() {
            if profile.defer_hit {
                continue;
            }
            let impact = shaped(index);
            let hits = opening + impact.energy;
            if profile.spell_targets
                && let FollowTiming::Interval { gap, count } = follow
                && count > 0
            {
                // Each further hit of the cast selects its targets again.
                let owner = self.actors[i].seq;
                let mode = self.actors[i].attack_mode;
                let mut remaining = count;
                let mut shot = impact;
                shot.energy = 0;
                self.schedule_periodic(Cadence::delayed(f64::from(gap) * self.dt()), Some(i), move |b| {
                    let a = &b.actors[i];
                    if !a.alive
                        || !a.active
                        || a.seq != owner
                        || a.attack_mode != mode
                        || a.attacks != volley
                        || a.cast_open != Some(owner)
                        || a.cannot_use_abilities()
                    {
                        return false;
                    }
                    let (mut candidates, _) = b.target_selection(i);
                    b.select_attack_targets(i, &mut candidates);
                    let Some(&target) = candidates.first() else {
                        b.end_attack_cast(i);
                        return false;
                    };
                    match throw {
                        Some(throw) => b.launch(i, target, throw, scale, kind, profile.hits, shot),
                        None => b.strike(
                            i,
                            target,
                            kind,
                            scale,
                            profile.hits,
                            shot,
                            Contact::Whole(None),
                        ),
                    }
                    remaining -= 1;
                    remaining > 0
                });
            }
            if kind == DamageType::Heal {
                let shot = HealShot {
                    scale: scale * profile.heal_scale,
                    element_ratio: profile.element_heal_ratio,
                    is_skill,
                    first: index == 0,
                    sp: at.map(|attack| attack.heal_hit_sp),
                    recovery,
                    launch: (self.actors[i].seq, self.actors[i].s.atk),
                };
                if repeated_heal {
                    // The spells of the timing record: the first and each follow-up.
                    let count = 1 + (1..).take_while(|&n| follow.delay(n) > 0).count();
                    self.repeat_heal(i, Some(j), shot, count, follow.delay(1));
                }
                // the skill's own heal ability while it is live (a recovery cast is the skill's), else the default
                let flight = c
                    .skill
                    .as_ref()
                    .filter(|_| skill_live || recovery.is_some())
                    .and_then(|k| k.heal_flight)
                    .or(p.heal_flight);
                if let Some(HealFlight::Projectile(speed)) = flight {
                    self.enemy_projectile(i, EnemyShotTarget::Homing(j), speed, false, move |b, patient, _, _| {
                        if let Some(j) = patient {
                            b.land_heal(i, j, shot);
                        }
                    });
                } else {
                    self.land_heal(i, j, shot);
                }
            } else if let Some(throw) = profile.projectile.throw().filter(|_| {
                profile.ranged && (self.actors[j].is_enemy() || self.is_registered_ally_target(j))
            }) {
                if profile.projectile == Projectile::Boomerang {
                    self.throw_boomerang(
                        i,
                        j,
                        throw.speed,
                        FlyingAttack {
                            kind,
                            scale,
                            hits,
                            impact,
                        },
                    );
                } else {
                    self.launch(i, j, throw, scale, kind, hits, impact);
                }
            } else {
                let part = if opening == profile.hits { Contact::Whole(None) } else { Contact::Opening };
                self.strike(i, j, kind, scale, hits, impact, part);
            }
        }
        self.on_attack(i, &targets, is_skill, None);
        if let Some(k) = &c.skill {
            if self.actors[i].uses_skill_attack(k) {
                self.on_skill_attack_performed(i, &targets);
                if self.actors[i].active && k.kind == SkillKind::Ammo {
                    if self.actors[i].last_round {
                        return true;
                    }
                    let mut count = usize::from(!no_ammo && !profile.preserve_ammo);
                    self.on_skill_ammo_cost(i, &mut count);
                    for _ in 0..count {
                        if !self.actors[i].active {
                            break;
                        }
                        if self.spend_skill_ammo(i, 1, Some(k)) && self.actors[i].active {
                            let kind = if melee { AttackKind::Melee } else { AttackKind::Normal };
                            if let Some(left) = self.last_round_tail(i, k, kind, immediate) {
                                let tick = self.tick;
                                let a = &mut self.actors[i];
                                a.last_round = true;
                                if k.ends_on_landing {
                                    a.closing_from = tick;
                                }
                                a.set_skill_time_left(left);
                                break;
                            }
                            self.end_skill(i);
                        }
                    }
                } else if k.attack.enabled
                    && matches!(k.kind, SkillKind::Instant | SkillKind::Charges)
                {
                    // The skill's own attack ends it. A normal attack cast before the skill opened keeps its
                    // own profile:
                    // it is not the skill's and recovers attack-type SP.
                    if is_skill {
                        if !super::skills::spell_strikes(k) || !self.actors[i].cast_live {
                            self.end_skill(i);
                        }
                    } else if k.sp_type == SpType::Attack {
                        self.gain_skill_points(i, 1., SpSource::Attack, SpGainOptions::default());
                    }
                }
            } else if k.sp_type == SpType::Attack {
                self.gain_skill_points(i, 1., SpSource::Attack, SpGainOptions::default());
            }
        }
        true
    }
    pub(in crate::engine) fn apply_attack_shield(&mut self, i: usize) {
        let Some(seat) = self.actors[i].field_owner else {
            return;
        };
        let player = &self.field.players[seat];
        let local = i - player.roster_start;
        let effects = player.effects(&self.effects);
        for s in effects.seat_hooks::<AttackShield>() {
            if let Some(key) = s.on_attack(local, self.actors[i].alive, &mut self.rng) {
                if !self.actors[i]
                    .buffs
                    .iter()
                    .any(|b| b.key == key && b.shield > 0)
                {
                    let mut b = Buff::new(key, Value::Null);
                    b.shield = 1;
                    self.actors[i].put(b);
                }
            }
        }
    }
    /// The unit a straight enemy projectile meets at (x, y): the nearest ally unit on the map within the
    /// selector radius that this projectile has not hit yet. Devices, trap-or-item summons and untargetable, invulnerable or
    /// sleeping units are skipped; camouflage does not protect. One unit per check.
    fn sweep_target(&self, sweep: &Sweep, x: f64, y: f64) -> Option<usize> {
        self.deployed_units()
            .filter(|&(j, a)| {
                a.is_default_ally()
                    && !a.hidden
                    && !a.flag(Flag::Untargetable)
                    && !a.flag(Flag::Invulnerable)
                    && !a.flag(Flag::Sleep)
                    // Ignore camouflage but skip invisible and otherwise untargetable allies.
                    && !a.flag(Flag::Stealth)
                    && !sweep.hit.contains(&j)
                    && a.overlaps_circle(x, y, sweep.radius)
            })
            .map(|(j, _)| j)
            .min_by(|&j, &k| {
                let d = |i: usize| (self.actors[i].x - x).powi(2) + (self.actors[i].y - y).powi(2);
                d(j).total_cmp(&d(k)).then(j.cmp(&k))
            })
    }
    pub(super) fn flights(&mut self) {
        if self.shots.is_empty() {
            return;
        }
        // Keep airborne shots in place. Callbacks see only shots launched
        // during this pass; those cannot advance until the next frame.
        let mut shots = std::mem::take(&mut self.shots);
        let mut arrivals = std::mem::take(&mut self.arrivals);
        let landed = Cell::new(false);
        for p in shots.extract_if(.., |p| {
            // The source is checked before anything else this frame.
            let source = &self.actors[p.a];
            if p.bound.is_some_and(|seq| !source.alive || source.seq != seq) {
                return true;
            }
            if p.launched == self.tick {
                return false;
            }
            if p.landed {
                p.linger -= self.dt();
                landed.set(p.linger <= 1e-9);
                return landed.get();
            }
            if let Some(j) = p.target {
                let t = &self.actors[j];
                if t.alive && !t.hidden && t.seq == p.seq {
                    (p.tx, p.ty) = t.position();
                } else if p.hit_dead {
                    p.target = None;
                } else {
                    return true;
                }
            }
            // Age the projectile in movement time and
            // check its lifetime before resolving contact.
            let time_scale = if p.base_speed > 0. {
                p.speed / p.base_speed
            } else {
                1.
            };
            p.age += self.dt() * time_scale;
            let (dx, dy) = (p.tx - p.x, p.ty - p.y);
            let d = hypot(dx, dy);
            let step = p.speed * self.dt();
            let expired = p.age >= p.max_age - 1e-9;
            // A straight projectile ends where it is when its life is over (it has no target to snap to); the others
            let line = matches!(p.impact, ShotImpact::Skill { sweep: Some(_), .. });
            let lands = d <= step || (expired && !line);
            if lands {
                (p.x, p.y) = (p.tx, p.ty);
            } else {
                p.x += (dx / d) * step;
                p.y += (dy / d) * step;
            }
            if !self.hooks.on_projectile_step.is_empty() {
                let mut flight = p.view();
                let mut cancel = false;
                self.on_projectile_step(&mut flight, &mut cancel);
                if cancel {
                    return true;
                }
                (p.x, p.y, p.tx, p.ty) = (flight.x, flight.y, flight.target_x, flight.target_y);
                p.speed = flight.speed;
                p.max_age = flight.max_age;
                p.hit_dead = flight.hit_dead;
                p.target = flight.target;
                p.seq = flight.target_deployment;
                p.source = flight.source;
                p.removable = flight.removable;
            }
            if let ShotImpact::Skill { sweep: Some(sweep), .. } = &mut p.impact {
                let point = (p.x, p.y);
                if self.actors[p.a].is_enemy() {
                    if let Some(j) = self.sweep_target(sweep, p.x, p.y) && sweep.meet(self, j, point) {
                        return true;
                    }
                } else if sweep.foes(self, point) {
                    return true;
                }
            }
            if lands && p.linger > 0. {
                p.landed = true;
                return false;
            }
            landed.set(lands);
            lands || expired
        }) {
            // An extracted shot may also have been cancelled or lost its target.
            if landed.take() {
                arrivals.push(p);
            }
        }
        shots.append(&mut self.shots);
        self.shots = shots;
        for p in arrivals.drain(..) {
            let target = p
                .target
                .filter(|&j| self.actors[j].alive && self.actors[j].seq == p.seq);
            match p.impact {
                ShotImpact::Skill { on_hit, .. } => on_hit(self, target, p.x, p.y),
                ShotImpact::Attack { damage, on_hit, .. } => damage.hit(self, p.a, target, (p.x, p.y), on_hit),
            }
        }
        self.arrivals = arrivals;
    }
}
