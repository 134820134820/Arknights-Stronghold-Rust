use super::*;
use hooks::StrikeProfile;
use simcore_model::replacement_skill::Register;
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(super) struct FlyingAttack {
    pub(super) kind: DamageType,
    scale: f64,
    hits: usize,
    impact: UnitImpact,
}

impl FlyingAttack {
    fn hit(self, battle: &mut Battle, source: usize, target: Option<usize>, (x, y): (f64, f64)) {
        if let Some(target) = target {
            battle.strike(
                source,
                target,
                self.kind,
                self.scale,
                self.hits,
                self.impact,
                Default::default(),
            );
            return;
        }
        let mut impact = self.impact;
        battle.read_splash_radius(source, &mut impact);
        if impact.splash > 0. {
            battle.on_attack_begin(source);
            let actor = &battle.actors[source];
            let amount = actor.s.atk * (self.scale * actor.mul(Attr::AtkScaleMul));
            battle.splash(source, None, (x, y), impact, self.kind, amount);
            battle.schedule_aftershocks(source, (x, y));
        }
        // An arriving shot still triggers its landing effects when it has lost its target.
        impact.attack_scale = self.scale;
        battle.on_attack_landed(source, (x, y), impact);
    }
}

/// The originating attack and deployment are carried across every leg of a boomerang.
#[derive(Clone)]
pub struct ReturningAttack {
    source: usize,
    deployment: u32,
    damage: FlyingAttack,
    sent_back: Rc<Cell<bool>>,
}

/// Position of a return leg, retained through the tick in which it reaches home.
#[derive(Clone, Debug)]
pub struct ReturnProgress(Rc<Cell<((f64, f64), bool)>>);

impl ReturnProgress {
    pub fn position(&self) -> ((f64, f64), bool) {
        self.0.get()
    }
}

impl ReturningAttack {
    pub fn is_skill(&self) -> bool {
        self.damage.impact.is_skill()
    }

    pub fn attack_id(&self) -> Option<u32> {
        self.damage.impact.source_attack
    }

    pub fn home(&self, battle: &Battle) -> bool {
        let actor = &battle.actors[self.source];
        actor.alive && actor.seq == self.deployment
    }

    pub fn hit(&self, battle: &mut Battle, target: usize, point: (f64, f64)) {
        self.damage.hit(battle, self.source, Some(target), point);
    }

    // Start the return flight, at most once per throw.
    pub fn come_back(&self, battle: &mut Battle, point: (f64, f64)) -> Option<ReturnProgress> {
        if !self.home(battle) || self.sent_back.replace(true) {
            return None;
        }
        let flight = self.clone();
        let progress = ReturnProgress(Rc::new(Cell::new((
            point,
            point == battle.actors[self.source].position(),
        ))));
        battle.projectile_from(
            self.source,
            point,
            self.source,
            3.75, // return speed, tiles per second
            true,
            move |battle, _, x, y| {
                if flight.home(battle) {
                    let out = &mut battle.actors[flight.source].boomerangs_out.1;
                    if *out > 0 {
                        *out -= 1;
                        battle.on_boomerang_caught(flight.source, &flight, (x, y));
                    }
                }
            },
        );
        if let Some(shot) = battle.shots.last_mut() {
            shot.return_progress = Some(progress.clone());
        }
        Some(progress)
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
            self.cd_period = self.interval();
            self.cd = if wait_first { self.cd_period } else { 0. };
            return;
        }
        let wind = self.attack_lead();
        self.cd = if wait_first {
            self.attack_period() + wind
        } else {
            wind
        };
    }
    /// The basic attack, or a skill picked in its place, can begin on the enemy's coming turn. The clock is the one
    /// `enemy_attack_step` is about to advance.
    pub fn attack_due(&self, now: f64) -> bool {
        if !self.attack_cycle() {
            let (wind, dt) = (self.attack_lead(), self.dt());
            return self.cd <= 1e-9 || (self.cd > wind + 1e-9 && self.cd - dt <= wind + 1e-9);
        }
        if self.swinging || !self.left_attack(now) {
            return false;
        }
        let left = countdown(self.cd, self.dt());
        self.cd <= 0.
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

    fn enemy_attack_disabled(&self) -> bool {
        self.flag(Flag::Fear)
            || self.flag(Flag::Disarm)
            || (self.flag(Flag::Tremble) && self.blocker.is_some())
    }

    /// Interrupt the enemy's basic attack under way: its strike does not come. As with a stun, the cooldown
    /// keeps its progress.
    pub fn interrupt_swing(&mut self) {
        self.swinging = false;
        self.swing.clear();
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
        let a = &self.actors[i];
        let unbalanced = now < a.unbalance_until - 1e-9;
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
                return;
            }
        }
        if now < self.actors[i].pause_until {
            return;
        }
        if self.actors[i].flag(Flag::NoMove) {
            self.actors[i].moving = false;
            return;
        }
        // Fear is checked after the attack: a retaliation can apply it before this same enemy
        // takes its movement step.
        if self.actors[i].flag(Flag::Fear) && !self.actors[i].hidden {
            if unbalanced || self.actors[i].flag(Flag::Unbalanced) {
                self.actors[i].moving = false;
            } else {
                self.move_feared(i);
            }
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
    /// ranged wind-up currently holds the enemy on its route.
    fn enemy_attack_step(&mut self, i: usize, now: f64, stunned: bool, unbalanced: bool) -> bool {
        let a = &mut self.actors[i];
        // Most enemies on most frames: walking, the attack ready, and nobody blocking them to strike.
        if !(stunned || unbalanced || a.hidden || a.swinging || a.cast_timed)
            && a.cd <= 0.
            && a.blocker.is_none()
            && a.wave.attack_profile.is_none()
            && a.wave.attack_turn.is_none()
            && a.pending_mode.is_none()
            && a.swing.is_empty()
            && a.palsy_deadline == f64::INFINITY
            && a.palsy_cast_deadline == f64::INFINITY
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
        let wave = a.enemy_attack_profile();
        // The blocked and the unblocked attack each restart their own cooldown, and an attack under way ends before the
        // enemy turns to the other.
        let mut ready = a.cd <= 0.;
        // The attack cooldown runs on through a stun. The stun drops the wind-up without resetting the cooldown.
        let prev = a.cd;
        if !a.hidden && a.cd > 0. {
            a.cd = countdown(a.cd, a.dt());
        }
        if (prev > 0. || a.cast_timed) && !a.swinging && a.cast_ends(now) {
            a.end_cast_cooldown();
            ready |= a.cd <= 0. && !a.swing_free;
        }
        if d.own_combat_cooldown(a.enemy_mode) {
            let other_ready = a.other_cd.0 <= 0.;
            if !a.hidden {
                a.other_cd.0 = countdown(a.other_cd.0, a.dt());
            }
            if a.blocker.is_some() != a.cd_of_combat
                && (stunned || (!a.swinging && a.held_turns == 0 && now >= a.attack_state_until - 1e-9))
            {
                a.cd_of_combat = !a.cd_of_combat;
                let clock = (a.cd, a.cd_period);
                (a.cd, a.cd_period) = a.other_cd;
                a.other_cd = clock;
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
            ready = if a.attack_cycle() { ready && a.left_attack(now) } else { a.cd <= a.attack_lead() + 1e-9 };
            a.settle_enemy_mode(now, ready);
        }
        if stunned || a.hidden || unbalanced || a.blocker.is_none() {
            a.attack_streak = None;
        }
        if a.swinging && (stunned || a.hidden || unbalanced) {
            a.swinging = false;
            a.swing.clear();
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
                a.swing.clear();
            }
        }
        // Palsy also catches a skill cast in the attack's place: if the cast still runs 2 s after it began,
        // the palsy interrupts it.
        if self.actors[i].palsy_cast_deadline.is_finite() {
            if self.actors[i].held_turns == 0 {
                self.actors[i].palsy_cast_deadline = f64::INFINITY;
            } else if now + 1e-9 >= self.actors[i].palsy_cast_deadline {
                self.actors[i].palsy_cast_deadline = f64::INFINITY;
                if self.interrupt_palsy(i) {
                    self.actors[i].set_held_turns(0);
                }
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
                    && a.swing.is_empty()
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
        let attack_ready = empty_attack
            || !a.swinging && if cycle.is_some() { ready } else { a.cd <= wind + 1e-9 };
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
                    .enemy_main_targets(i, radius, d.no_air_targets, wave)
                    .next()
                    .is_none();
            if let Some(clip) = attack_turn(self, i, ability, own_only) {
                let a = &mut self.actors[i];
                if may_attack && !empty_attack {
                    let (iv, period) = (a.interval(), a.attack_period());
                    (a.cd, a.cd_period) = if cycle.is_some() { (iv, iv) } else { (period + wind, period) };
                }
                a.swinging = false;
                a.swing.clear();
                a.hold_turns(cast_turns(a.frame(), clip));
                let palsied = a.attrs.has_palsy;
                a.palsy_cast_deadline = if palsied && clip > 0. {
                    now + 2.
                } else {
                    f64::INFINITY
                };
                return false;
            }
            // A skill that declined to cast may still have changed its owner.
            let a = &self.actors[i];
            may_attack = !a.hidden && !a.enemy_attack_disabled() && has_attack(a);
        }
        let a = &self.actors[i];
        if may_attack {
            if d.dmg_type == DamageType::Heal {
                if a.cd <= 0. && (ready || cycle.is_none()) {
                    self.enemy_heal(i, d.range_radius);
                }
            } else if if cycle.is_some() {
                !a.swinging && !ready
            } else {
                a.cd > wind + 1e-9
            } {
                self.actors[i].swinging = false;
                self.actors[i].swing.clear();
            } else {
                // A skill cast occupies the attack turn: the main attack starts only once the cast is over.
                if !a.swinging && a.held_turns == 0 {
                    let mut tg: Vec<_> = self
                        .enemy_main_targets(i, radius, d.no_air_targets, wave)
                        .collect();
                    if !tg.is_empty() && !selects_at_strike(cycle) {
                        self.lock_enemy_targets(i, wave, &mut tg);
                    }
                    if let Some(t) = cycle.filter(|_| !tg.is_empty()) {
                        let t = if in_streak { t.continued() } else { *t };
                        let (iv, slow) = (self.actors[i].interval(), self.actors[i].slow_down());
                        let a = &mut self.actors[i];
                        a.swing_timing = Some(t);
                        a.attack_streak = Some(a.seq);
                        a.cd_period = iv;
                        a.cd = a.cd.max(iv);
                        a.strike_tick = self.tick + t.strike_ticks(frame, iv, slow);
                        a.cast_timed = !t.group;
                        a.cast_seconds = t.swing(iv, slow).1;
                        a.swing_free = a.blocker.is_none() && !a.fixed_device;
                        a.attack_state_until = now + f64::from(t.cast_ticks(frame, iv, slow)) * frame.seconds;
                    } else if !tg.is_empty() && prev < wind {
                        self.actors[i].cd = wind;
                    }
                    // An attack begun under palsy is interrupted after 2 s if its strike has not come first.
                    let palsied = self.actors[i].attrs.has_palsy;
                    self.actors[i].palsy_deadline = if palsied && !tg.is_empty() {
                        now + 2.
                    } else {
                        f64::INFINITY
                    };
                    self.actors[i].swinging = !tg.is_empty();
                    self.actors[i].swing = self.lock(&tg);
                }
                if self.actors[i].swinging
                    && now + 1e-9 >= self.actors[i].palsy_deadline
                    && self.interrupt_palsy(i)
                {
                    let a = &mut self.actors[i];
                    a.swinging = false;
                    a.swing.clear();
                    a.palsy_deadline = f64::INFINITY;
                }
                // With known attack timing, end the pre-cast wait early if
                // every locked target has already died.
                if cycle.is_some_and(|t| t.interrupt)
                    && self.actors[i].swinging
                    && !self.actors[i].swing.iter().any(|&target| self.stands(target))
                {
                    let a = &mut self.actors[i];
                    a.swinging = false;
                    a.swing.clear();
                    a.cut_attack(now);
                    a.cd = 0.;
                }
                if !self.actors[i].swing.is_empty() {
                    if if cycle.is_some() {
                        self.tick < self.actors[i].strike_tick
                    } else {
                        self.actors[i].cd > 0.
                    } {
                        winding =
                            radius > 0. && self.actors[i].blocker.is_none() && !d.attack_moves;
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

    fn enemy_target_count(&self, i: usize, wave: EnemyAttackProfile) -> usize {
        let base = wave.max_targets.unwrap_or(1) as f64;
        (base + self.actors[i].add(Attr::MaxTargets).floor()).max(1.) as usize
    }

    fn enemy_attack(&mut self, i: usize, radius: f64, wave: EnemyAttackProfile) {
        let d = self.actors[i].enemy.clone().unwrap();
        let locked = std::mem::take(&mut self.actors[i].swing);
        // A target locked as the attack began is struck while it lives, out of reach or no longer selectable. An attack
        // that takes its targets at the strike wants them selectable, except the blocker: an enemy swings at a unit
        // still in its entrance and does it no harm.
        let picks = selects_at_strike(self.actors[i].swing_timing.as_ref());
        let still = |b: &Self, j: usize| {
            b.actors[j].alive
                && (!picks && !b.actors[j].hidden
                    || (b.actors[i].blocker == Some(j) && !(radius > 0. && wave.block_free))
                    || b.enemy_can_target(i, j, radius > 0.))
        };
        let mut tg: Vec<_> = locked
            .into_iter()
            .filter(|&target| self.stands(target) && still(self, target.0))
            .map(|(j, _)| j)
            .collect();
        if tg.is_empty() {
            // If no target survives until impact, end the cast and
            // clear its cooldown. The attack remains available.
            let now = self.time();
            self.actors[i].cut_attack(now);
            self.actors[i].cd = 0.;
            return;
        }
        if picks {
            self.lock_enemy_targets(i, wave, &mut tg);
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
            projectile: Projectile::Orb,
            priority: None,
            max_targets: self.enemy_target_count(i, wave),
            defer_hit: false,
            preserve_ammo: false,
            spell_targets: false,
            bonus_arts_scale: 0.,
        };
        self.on_before_attack(i, &mut tg, false, &mut profile);
        if tg.is_empty() || !self.actors[i].alive {
            return;
        }
        tg.retain(|&j| still(self, j));
        self.record_skill_attack(i);
        let volley = Some(self.actors[i].attacks);
        let deployments = self.lock(&tg);
        for &j in &tg {
            if profile.defer_hit {
                continue;
            }
            if let Some(speed) = shot_speed {
                let mut impact = UnitImpact::default();
                impact.source_attack = volley;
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
                        i,
                        j,
                        profile.damage,
                        self.actors[i].s.atk * profile.attack_scale,
                        AttackPath::Melee,
                        false,
                        volley,
                    );
                }
            }
        }
        self.on_attack(i, &tg, false, Some(&deployments));
        if !self.actors[i].attack_cycle() {
            // without attack timing the cooldown restarts at the strike; otherwise it started with the attack
            self.actors[i].cd = self.actors[i].attack_period();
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
        if a.flag(Flag::Untargetable) || a.flag(Flag::Sleep) {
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
        speed: f64,
        scale: f64,
        kind: DamageType,
        hits: usize,
        impact: unit_runtime::UnitImpact,
    ) {
        self.launch_attack(
            i,
            Some(j),
            self.actors[j].position(),
            speed,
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
        let Some(speed) = k.attack.projectile.unwrap_or(c.profile.projectile).speed() else {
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
        damage.impact.source_attack = Some(self.actors[i].attacks);
        self.launch_attack(i, None, point, speed, damage);
        self.emit_skill_attack(i, &[]);
        self.on_skill_attack_performed(i, &[]);
        self.on_attack_end(i);
    }

    fn launch_attack(
        &mut self,
        i: usize,
        target: Option<usize>,
        (tx, ty): (f64, f64),
        speed: f64,
        mut damage: FlyingAttack,
    ) {
        let a = &self.actors[i];
        damage.impact.path = AttackPath::Ranged;
        self.next_skill_shot += 1;
        let bound = damage.impact.is_skill()
            && a.skill_definition().is_some_and(|k| k.stops_with_source);
        self.shots.push(Shot {
            bound: bound.then_some(a.seq),
            source: Some(i),
            removable: true,
            hit_dead: damage.impact.splash > 0.,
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
            max_age: DEFAULT_PROJECTILE_AGE,
            return_progress: None,
            sweep: None,
            impact: ShotImpact::Attack {
                id: self.next_skill_shot,
                damage,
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
        let actor = &mut self.actors[source];
        let deployment = actor.seq;
        if actor.boomerangs_out.0 != deployment {
            actor.boomerangs_out = (deployment, 0);
        }
        actor.boomerangs_out.1 += 1;
        let from = actor.position();
        damage.impact.path = AttackPath::Ranged;
        let flight = ReturningAttack {
            source,
            deployment,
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
                    flight.damage.hit(battle, source, target, point);
                }
                if !flight.home(battle) {
                    return;
                }
                let mut handled = false;
                battle.on_boomerang_onward(source, &flight, target, point, &mut handled);
                if !handled {
                    flight.come_back(battle, point);
                }
            },
        );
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

    pub(super) fn strike(
        &mut self,
        i: usize,
        j: usize,
        kind: DamageType,
        scale: f64,
        hits: usize,
        mut impact: unit_runtime::UnitImpact,
        follow: simcore_model::wave_content::FollowTiming,
    ) {
        self.on_attack_begin(i);
        let c = self.actors[i].op.clone();
        impact.attack_scale = scale;
        impact.main_target = Some(j);
        let scale = scale * self.actors[i].mul(Attr::AtkScaleMul);
        let profile_scale = self.unit_attack_scale(i, j, impact);
        // The tactician multiplier is read once, before the volley.
        let reinforcement_scale = self.reinforcement_scale(i, j);
        let atk = self.actors[i].s.atk;
        let funnel = self.unit_funnel_scale(i, j, impact);
        let hits = c
            .as_ref()
            .filter(|_| !impact.is_skill())
            .and_then(|unit| unit.attack_hit_count)
            .map_or(hits, |count| count(self.actors[i].content(), hits));
        let body_hits = match impact.funnel {
            // The body's hit count is independent of the drone's.
            Some(unit_runtime::FunnelImpact::Primary) => impact
                .funnel_body_hits
                .map_or(1, std::num::NonZeroUsize::get),
            Some(unit_runtime::FunnelImpact::Secondary) => 0,
            Some(unit_runtime::FunnelImpact::Released) | None => hits,
        };
        let released = matches!(impact.funnel, Some(unit_runtime::FunnelImpact::Released));
        let profile_scale = if released {
            profile_scale * funnel.unwrap_or(1.)
        } else {
            profile_scale
        };
        let deal = move |b: &mut Battle| {
            let mut amt = atk * scale * profile_scale;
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
                        t.blocker.is_some(),
                        true,
                        front,
                        &mut b.rng,
                    ) {
                        stun = Some(s);
                    }
                }
            }
            let amount = b.attack_damage_with_skill(
                i,
                j,
                kind,
                amt * reinforcement_scale,
                impact.path,
                impact.is_skill(),
                impact.source_attack,
            );
            if let Some(s) = stun {
                b.status(i, j, Status::Stun, s);
            }
            amount
        };
        // Each additional strike waits for the next hit frame of the swing. Attack hooks, SP and ammo are
        // handled once per swing; damage and on-hit talents run at each contact.
        let owner = self.actors[i].seq;
        let target = self.actors[j].seq;
        let mode = self.actors[i].attack_mode;
        let attack = self.actors[i].attacks;
        // a forced attack has no cast to be cut short
        let casting = self.actors[i].cast_open.is_some();
        // The effects a multi-strike attack puts on its target come with the last strike
        let last = body_hits.saturating_sub(1);
        let feeds_later = follow.delay(last) > 0;
        for n in 0..body_hits {
            if !self.actors[j].alive {
                break;
            }
            let frames = follow.delay(n);
            if frames == 0 {
                impact.main_damage_dealt += deal(self);
            } else {
                self.after_effect(f64::from(frames) * self.dt(), false, move |b| {
                    let a = &b.actors[i];
                    if a.alive
                        && a.seq == owner
                        && a.attack_mode == mode
                        && a.attacks == attack
                        && (!casting || a.cast_open == Some(owner))
                        && !a.cannot_use_abilities()
                        && b.actors[j].alive
                        && b.actors[j].seq == target
                    {
                        deal(b);
                        if n == last {
                            b.on_attack_hit(i, j, impact);
                        }
                    }
                });
            }
        }
        if let Some(addition) = funnel.filter(|_| !released) {
            for _ in 0..hits {
                if !self.actors[j].alive {
                    break;
                }
                let mut damage =
                    DamageEvent::new(Some(i), kind, atk * scale * profile_scale * addition);
                damage.attack_type = AttackType::Addition;
                damage.is_skill = impact.is_skill();
                damage.source_attack = impact.source_attack;
                damage.tags = vec!["addition", "funnel"];
                self.deal_damage(j, damage);
            }
        }
        if let Some(c) = &c {
            let skill_status = c
                .skill
                .as_ref()
                .filter(|_| impact.is_skill())
                .and_then(|skill| skill.attack.hit_status.as_ref());
            if let Some(s) = skill_status.or(c.profile.status.as_ref())
                && self.actors[j].alive
            {
                self.status(i, j, s.status, s.duration);
            }
        }
        self.on_main_attack_hit(i, j, impact);
        self.read_splash_radius(i, &mut impact);
        if impact.splash > 0. {
            let (x, y) = (self.actors[j].x, self.actors[j].y);
            self.splash(i, Some(j), (x, y), impact, kind, atk * scale);
        }
        if let Some(chain) = impact.chain {
            self.chain_damage(i, j, kind, atk * scale, chain, impact.source_attack);
        }
        self.schedule_aftershocks(i, self.actors[j].position());
        if !feeds_later {
            self.on_attack_hit(i, j, impact);
        }
        self.on_attack_landed(i, self.actors[j].position(), impact);
    }
    pub fn record_skill_attack(&mut self, unit: usize) {
        let now = self.time();
        self.actors[unit].record_attack(now);
    }

    pub fn emit_skill_attack(&mut self, unit: usize, targets: &[usize]) {
        self.on_attack(unit, targets, true, None);
    }

    /// One tick of the skill clock: content tick, duration, time recovery, then the automatic cast rules.
    fn skill_tick(&mut self, i: usize, k: &SkillContent) {
        let now = self.time();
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
                && self.actors[i].time_left.is_finite()
                && self.actors[i].closing_from != self.tick
            {
                self.actors[i].fields.time_left -= self.dt();
                if self.actors[i].time_left <= 1e-9 && self.actors[i].active {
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
        if k.sp_type == SpType::Time && recovering && a.alive {
            let rate = a.s.sp_rate;
            if rate > 0. {
                self.gain_skill_points(
                    i,
                    rate * self.dt(),
                    SpSource::Time,
                    SpGainOptions::default(),
                );
            }
        }
        // An official trigger casts only in the battle's poll (official_poll_pass).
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
                && self.actors[i].ready(k, now, false)
            {
                self.register_replacement(i, k);
            }
            return;
        }
        let a = &self.actors[i];
        if !a.ready(k, now, false) {
            return;
        }
        if !timed && !k.attack.enabled && now < a.next_cast - 1e-9 {
            return;
        }
        match self.tick_rule_satisfied(i, k) {
            Some(true) => {
                self.activate(i, k);
            }
            Some(false) => {}
            None => {
                let c = self.actors[i].op.clone().unwrap();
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
            || !a.ready(k, ready_at, false)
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
        if swing > a.cd {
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
        if !self.actors[i].ready(k, now, false)
            || self.actors[i].skill_trigger(k).0 != SkillTrigger::Default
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
            actor.cd = actor.cd.max(actor.interval());
        }
    }
    pub(super) fn ally_turn(&mut self, i: usize) {
        let dt = self.dt();
        let c = self.actors[i].op.clone().unwrap();
        if let Some(k) = &c.skill {
            self.skill_tick(i, k);
        }
        if !self.actors[i].alive {
            return;
        }
        let stunned = self.actors[i].flag(Flag::Stun);
        // The attack cooldown runs on through a stun, as for enemies.
        let ready = self.actors[i].cd <= 0.;
        let casting = self.actors[i].attack_casting();
        if !ready {
            self.actors[i].cd = countdown(self.actors[i].cd, dt);
        }
        // A cast holds the skill state (set by cast_skill, running down from the next tick) while the attack
        // cooldown runs on. An owner that cannot use abilities (stunned, frozen and the like) leaves that
        // state and the cast is interrupted, unless it is uninterruptible in its pre-delay. Nothing else
        // interrupts it: a cast that does not enter the skill state runs on through the stun.
        let stopped = self.actors[i].cannot_use_abilities()
            && !(c
                .skill
                .as_ref()
                .and_then(|k| k.cast.as_ref().ok())
                .is_some_and(|cast| cast.uninterruptible)
                && self.actors[i].spell_pending);
        // A replacement skill takes the attack's place even if its effect is a spell rather than a strike, so
        // what stops an attack interrupts it, without an SP refund. A replacement that is only registered has
        // no wind-up or pending spell to interrupt.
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
        if self.actors[i].skill_hold > 0. {
            let a = &mut self.actors[i];
            if stopped {
                a.skill_hold = 0.;
            } else if a.hold_tick != self.tick {
                a.skill_hold = if a.skill_hold - dt > 1e-9 {
                    a.skill_hold - dt
                } else {
                    0.
                };
            }
        }
        if !self.actors[i].held.is_empty() {
            self.enforce_capacity(i);
        }
        self.finish_elapsed_attack(i);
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
            self.no_attack_target(i);
            return;
        }
        self.start_ready_attack(i, &c);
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
        // A skill that picks its targets at the spell rolls the random target at release, not here.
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
        Some(skill.map_or((None, w.default.as_ref()), |(id, t)| (Some(id.as_str()), t.as_ref())))
    }
    /// The unit is in a state that has no attack (`attack_state`).
    pub(super) fn state_has_no_attack(&self, i: usize) -> bool {
        self.actors[i]
            .op
            .as_ref()
            .and_then(|c| c.attack_windup.as_ref())
            .is_some_and(|w| w.some_state_idle)
            && self.attack_state(i).is_some_and(|(_, t)| t.is_none())
    }
    /// The timing of the attack the unit makes in its present state, as it faces. Only a unit built without any
    /// records strikes at once. An attack made in a state that has none has no timing to use: the battle reports
    /// it.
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
    /// Seconds from the strike of the attack under way to the event the action on the unit itself waits for,
    /// when both are played by one clip.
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
        a.cd = a.cd.max(iv);
        a.cd_period = iv;
        a.cast_timed = !t.group;
        a.cast_seconds = t.swing(iv, slow).1;
        a.strike_tick = tick + ticks;
        a.attack_state_until = now + f64::from(cast_ticks) * frame.seconds;
        a.swing = locked;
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
            seq: a.seq,
            select: t.select,
            three,
        };
        a.cast_open = Some(a.seq);
        a.attack_streak = Some(a.seq);
        self.set_windup(i, Some(w));
        if ticks == 0 {
            self.windup_tick(i);
        }
    }
    /// A wind-up under way: true once it is over (struck, or ended without a target), false while it runs on.
    fn windup_tick(&mut self, i: usize) -> bool {
        let Some(w) = self.windup(i) else { return true };
        if w.seq != self.actors[i].seq || !self.actors[i].alive {
            self.cancel_windup(i);
            return true;
        }
        // The attack interval changed during a three-part wind-up
        if let Some(p) = w.three
            && (self.actors[i].interval() - p.iv).abs() > 1e-12
        {
            self.three_rescale(i, p);
        }
        // Cancel the pre-cast wait if interrupt-on-target-death is enabled and no locked target survives.
        let lost = w.interrupt && !self.actors[i].swing.iter().any(|&target| self.stands(target));
        if !lost && self.tick < self.actors[i].strike_tick {
            return false;
        }
        // the wind-up is over; the attack state runs on to the cast's end — not cancel_windup, which cuts it.
        // The locked targets still alive, in their order (the swing itself is left empty)
        self.set_windup(i, None);
        let a = &mut self.actors[i];
        a.swinging = false;
        let prepared = match w.action {
            WindupAction::Strike(prepared) => prepared,
            WindupAction::Owner(release) => {
                release(self, i);
                return true;
            }
        };
        let mut live = std::mem::take(&mut a.swing);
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
                let (mut t, _) = self.target_selection(i);
                t.retain(|&j| self.actors[j].alive);
                if !t.is_empty() {
                    self.select_attack_targets(i, &mut t);
                }
                t
            };
        // A spell that selects its targets at release may go off with no recipient.
        // Only a target lost before release refunds the charge.
        if (lost || targets.is_empty())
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
        if lost
            || targets.is_empty()
            || !self.ally_attack_with(i, targets, w.melee, false, None, Some(prepared))
        {
            self.actors[i].cd = 0.;
            self.actors[i].attack_state_until = f64::NEG_INFINITY;
            // the target is gone: the cast ends here
            self.end_attack_cast(i);
        }
        true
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
        let blocked = modes[mode].is_none()
            || simcore_model::skill_cast_state::never_trigger(
                a.character_id().unwrap_or_default(),
                mode,
            );
        self.actors[i].attack_mode = mode;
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
        if modes[mode].is_some() {
            self.actors[i].reset_attack_cooldown();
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
    /// The operator's wind-up under way (Battle::windups).
    fn windup(&self, i: usize) -> Option<Windup> {
        if self.actors[i].windup_on {
            self.windups.get(i).copied().flatten()
        } else {
            None
        }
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
            a.swing.clear();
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
        self.actors[i].cd = self.actors[i].cd.max(self.actors[i].interval());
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
            (t.swing(iv, slow).1 / self.dt() + 1e-7).round() as u32
        } else {
            return Some(None);
        };
        Some(Some(
            f64::from(end.saturating_sub(t.strike_ticks(frame, iv, slow)) + 1) * self.dt(),
        ))
    }

    /// Whether the cast goes on because its last round is in the air, past the end of the clip too.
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
        !targets.is_empty() && self.ally_attack(i, targets, melee, no_ammo, None)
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
    // Heal `count` times within one cast. Each pulse searches again and prefers an injured ally
    // that has not been healed in this cast.
    fn repeat_heal(&mut self, i: usize, first: usize, mut shot: HealShot, count: usize, gap: u32) {
        let (deployment, attack) = (self.actors[i].seq, self.actors[i].attacks);
        let mode = self.actors[i].attack_mode;
        let mut healed = vec![first];
        let mut remaining = count.saturating_sub(1);
        shot.first = false;
        self.every_owned_effect(i, f64::from(gap) * self.dt(), false, move |b| {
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
        let mut amt = self.actors[i].s.atk * shot.scale;
        // A far heal (beyond 2 tiles, Chebyshev distance) is scaled down.
        if let Some(far) = p.far_heal_scale {
            let ((r0, c0), (r1, c1)) = (self.actors[i].tile(), self.actors[j].tile());
            if (r1 - r0).abs().max((c1 - c0).abs()) > 2 {
                amt *= far;
            }
        }
        if shot.element_ratio != 0. {
            self.heal_element(j, self.actors[i].s.atk * shot.element_ratio, None);
        }
        let outer = self.heal_shot_skill.replace(shot.is_skill);
        if p.heal_chain.is_some() {
            if let Some((duration, scale)) = shot.recovery {
                let base = amt * self.actors[i].mul(Attr::AtkScaleMul);
                let healed = self.heal_sequence(i, j, base);
                for &target in &healed {
                    self.recovery_camouflage(i, target, duration);
                }
                self.recovery_over_time(i, healed, duration, scale);
            } else {
                self.heal_sequence(i, j, amt);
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
            projectile: at.and_then(|a| a.projectile).unwrap_or(p.projectile),
            ranged: p.attack == "ranged" && !melee,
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
        }
    }
    /// The attack on TARGETS: PREPARED is what the hooks made of it as its wind-up began (no hooks now); None runs them here.
    /// An attack without a clip strikes at fixed delays. They pass alike when the unit's own code releases the
    /// attack.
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
        if targets.is_empty() || !self.actors[i].alive {
            return false;
        }
        let c = self.actors[i].op.clone().unwrap();
        let p = &c.profile;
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
        // A multi-hit heal selects one recipient per pulse, not all of them together.
        // Keep the candidate limit but commit only the first.
        let repeated_heal = kind == DamageType::Heal && follow.delay(1) > 0;
        if repeated_heal {
            targets.truncate(1);
        }
        for (index, &j) in targets.iter().enumerate() {
            if profile.defer_hit {
                continue;
            }
            let mut impact = impacts[index.min(1)];
            impact.source_attack = Some(volley);
            impact.splash = profile.splash_radius;
            // The splash follows the live profile unless a listener changed its radius.
            impact.live_splash = !is_skill && !melee && impact.splash == p.splash_radius;
            impact.bonus_arts_scale = profile.bonus_arts_scale;
            impact.energy = if index == 0 { energy } else { 0 };
            let hits = profile.hits + impact.energy;
            if profile.spell_targets
                && let simcore_model::wave_content::FollowTiming::Interval { gap, count } = follow
                && count > 0
            {
                // Each further hit of the cast selects its targets again.
                let owner = self.actors[i].seq;
                let speed = profile.projectile.speed().filter(|_| profile.ranged);
                let mode = self.actors[i].attack_mode;
                let mut remaining = count;
                let mut shot = impact;
                shot.energy = 0;
                self.every_owned_effect(i, f64::from(gap) * self.dt(), false, move |b| {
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
                    match speed {
                        Some(speed) => b.launch(i, target, speed, scale, kind, profile.hits, shot),
                        None => b.strike(
                            i,
                            target,
                            kind,
                            scale,
                            profile.hits,
                            shot,
                            Default::default(),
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
                };
                if repeated_heal {
                    // The spells of the timing record: the first and each follow-up.
                    let count = 1 + (1..).take_while(|&n| follow.delay(n) > 0).count();
                    self.repeat_heal(i, j, shot, count, follow.delay(1));
                }
                // the skill's own heal ability while it is live (a recovery cast is the skill's), else the default
                let flight = c
                    .skill
                    .as_ref()
                    .filter(|_| skill_live || recovery.is_some())
                    .and_then(|k| k.heal_flight)
                    .or(p.heal_flight);
                let (a, b) = (&self.actors[i], &self.actors[j]);
                let delay = flight.map_or(0., |f| {
                    f.seconds(crate::math::hypot(b.x - a.x, b.y - a.y), self.dt())
                });
                if delay > 0. {
                    self.after_effect(delay, false, move |b| b.land_heal(i, j, shot));
                } else {
                    self.land_heal(i, j, shot);
                }
            } else if let Some(speed) = profile.projectile.speed().filter(|_| {
                profile.ranged && (self.actors[j].is_enemy() || self.is_registered_ally_target(j))
            }) {
                if profile.projectile == Projectile::Boomerang {
                    self.throw_boomerang(
                        i,
                        j,
                        speed,
                        FlyingAttack {
                            kind,
                            scale,
                            hits,
                            impact,
                        },
                    );
                } else {
                    // A ranged unit can also make a multi-hit attack (Bacchus S1).
                    // Each hit launches its own projectile and hit effects.
                    let mut first = hits;
                    let target = self.actors[j].seq;
                    let mode = self.actors[i].attack_mode;
                    let owner = self.actors[i].seq;
                    for frames in (1..profile.hits)
                        .map(|n| follow.delay(n))
                        .filter(|&t| t > 0)
                    {
                        first -= 1;
                        self.after_effect(f64::from(frames) * self.dt(), false, move |b| {
                            let a = &b.actors[i];
                            if a.alive
                                && a.seq == owner
                                && a.attack_mode == mode
                                && a.attacks == volley
                                && a.cast_open == Some(owner)
                                && !a.cannot_use_abilities()
                                && b.actors[j].alive
                                && b.actors[j].seq == target
                            {
                                b.launch(i, j, speed, scale, kind, 1, impact);
                            }
                        });
                    }
                    self.launch(i, j, speed, scale, kind, first, impact);
                }
            } else {
                self.strike(i, j, kind, scale, hits, impact, follow);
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
            // land on their target when theirs is over.
            let lands = d <= step || (expired && p.sweep.is_none());
            if lands {
                (p.x, p.y) = (p.tx, p.ty);
            } else {
                p.x += (dx / d) * step;
                p.y += (dy / d) * step;
            }
            if !self.hooks.on_projectile_step.is_empty() || p.return_progress.is_some() {
                let mut flight = p.view();
                let mut cancel = false;
                self.on_projectile_step(&mut flight, &mut cancel);
                if let Some(progress) = &p.return_progress {
                    let point = (flight.x, flight.y);
                    progress
                        .0
                        .set((point, point == (flight.target_x, flight.target_y)));
                }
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
            if let Some(sweep) = p.sweep.as_mut()
                && let Some(j) = self.sweep_target(sweep, p.x, p.y)
            {
                sweep.hit.push(j);
                let meet = Rc::clone(&sweep.on_meet);
                if meet(self, j, p.x, p.y) {
                    return true;
                }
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
                ShotImpact::Attack { damage, .. } => damage.hit(self, p.a, target, (p.x, p.y)),
            }
        }
        self.arrivals = arrivals;
    }
}
