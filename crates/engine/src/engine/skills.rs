use super::*;
use simcore_model::skill_cast_state::ChargeUp;

/// Eligibility for a content-triggered cast.
#[derive(Clone, Copy)]
pub enum SkillActivation {
    DefaultTrigger,
    /// Forced cast uses stored charges and bypasses the automatic-operation cooldown.
    StoredCharge,
    Explicit,
    /// A cast made right before an attack may bypass silence while respecting the operation cooldown.
    IgnoreSilence,
    Prepare(fn(&mut Actor) -> bool),
    /// An owner-triggered summon skill requires an available charge
    /// and a summon able to act, unsilenced and not already casting.
    Remote,
}

/// The skill's effect is its own attack, cast in the skill state (W S1, Pozyomka S2, Virtuosa S1,
/// Chongyue S1/S3, Mudrock S2, ...): the strike comes when the spell does.
pub(super) fn spell_strikes(k: &SkillContent) -> bool {
    matches!(k.kind, SkillKind::Instant | SkillKind::Charges)
        && k.attack.enabled
        && k.cast.as_ref().is_ok_and(|cast| cast.switch)
}

// A duration can measure just the damaging part of a sequence. The
// following animated children still cast even after the buff is gone.
// Exclude channels held until the skill ends and immediate state exits.
fn timed_sequence(k: &SkillContent, interval: f64) -> bool {
    k.kind == SkillKind::Duration
        && k.cast.as_ref().is_ok_and(|cast| {
            if !cast.switch
                || !matches!(
                    cast.hold,
                    simcore_model::unit_content::CastHold::Sequence(_)
                )
            {
                return false;
            }
            let end = cast.hold.end(interval);
            end.seconds.is_finite() && !end.exit
        })
}

/// How a skill's cast finishes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum CastFinish {
    Done,
    /// Left the skill state before its end: the owner cannot use abilities.
    Interrupted,
    /// No target when the spell came.
    NoTarget,
}

/// Whether the cast starts at full charges, judged before any SP is spent.
fn judge_charge(u: &mut Actor, k: &SkillContent) {
    u.charged_cast = k.charges > 1 && u.charges >= k.charges;
}

/// Spends the current cost and clamps the remaining SP. A charge-up skill's cast takes every stored charge and
/// the unfinished bar.
fn spend_charge(u: &mut Actor, k: &SkillContent) {
    let empties = match k.charge_up {
        Some(ChargeUp::EveryCast) => true,
        Some(ChargeUp::WhenFull) => u.charged_cast,
        None => false,
    };
    if empties {
        u.clear_skill_points();
        return;
    }
    let full = u.charges >= k.charges;
    u.charges = u.charges.saturating_sub(1);
    if full {
        u.sp = (u.sp - u.sp_cost(k)).max(0.);
        if u.sp > 0. {
            u.normalize_sp(k);
        }
    } else if k.charges == 1 {
        u.sp = 0.;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SkillEndMode {
    Normal,
    Stopped,
}

/// Where an SP gain comes from, exposed to the SP-gain listeners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpSource {
    Time,
    Attack,
    Hurt,
    Init,
    Talent,
    Skill,
    Trait,
    Module,
    Bond,
    Item,
    Garrison,
    Device,
    Refund,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SpGainOptions {
    pub ignore_lock: bool,
    pub silent: bool,
}

impl SpGainOptions {
    pub const IGNORE_LOCK: Self = Self {
        ignore_lock: true,
        silent: false,
    };
}

impl Actor {
    pub(super) fn has_held_talents(&self) -> bool {
        self.op.as_ref().is_some_and(|op| {
            op.talents
                .iter()
                .any(|talent| talent.held_buff_key().is_some())
        })
    }

    pub(super) fn total_skill_points(&self, skill: &SkillContent) -> f64 {
        if skill.kind == SkillKind::Passive {
            return 0.;
        }
        let cost = self.sp_cost(skill);
        if self.charges >= skill.charges {
            skill.charges.saturating_sub(1) as f64 * cost + self.sp
        } else {
            self.charges as f64 * cost + self.sp
        }
    }

    /// Total SP over the skill's full capacity, including stored charges.
    pub fn skill_point_ratio(&self) -> f64 {
        let Some(skill) = self.skill_definition() else {
            return 0.;
        };
        let capacity = skill.charges as f64 * self.sp_cost(skill);
        if capacity > 0. {
            (self.total_skill_points(skill) / capacity).min(1.)
        } else {
            0.
        }
    }

    /// Replace the active cast timer. None keeps the cast active without a time limit.
    pub fn set_skill_time_left(&mut self, duration: Option<f64>) {
        self.fields.time_left = duration.map_or(f64::INFINITY, |duration| duration.max(0.01));
    }

    /// Keep a stopped cast active for a content-managed continuation.
    pub fn resume_skill_without_events(&mut self) {
        self.fields.presence.set_active(true);
    }

    /// Subtract time from a content-managed clock, retaining the exact remaining duration.
    pub fn elapse_skill_time(&mut self, seconds: f64) {
        self.fields.time_left -= seconds;
    }
}

impl Battle {
    // Install the checks of talents that hold a buff while their condition is met, in kit order.
    pub(super) fn install_held_talents(&mut self, i: usize) {
        if !self.actors[i].has_held_talents() {
            return;
        }
        self.hooks
            .on_deploy
            .on_owned(i, 0, false, |b, deployed, _| {
                if b.hook_owner() == Some(deployed) {
                    b.refresh_held_talents(deployed);
                }
            });
        self.hooks.on_battle_start.on_owned(i, 0, false, |b| {
            b.refresh_held_talents(b.hook_owner().unwrap());
        });
        self.hooks.on_tick.on_owned(i, 0, false, |b, _| {
            b.refresh_held_talents(b.hook_owner().unwrap());
        });
    }

    fn refresh_held_talents(&mut self, i: usize) {
        let actor = &self.actors[i];
        if !actor.alive || (i >= self.n_ops && !actor.is_operator()) {
            return;
        }
        let c = actor.op.clone().unwrap();
        for talent in &c.talents {
            let Some(key) = talent.held_buff_key() else {
                continue;
            };
            let u = &mut self.actors[i];
            let on = match talent {
                Talent::WhileBlocking { .. } | Talent::DefWhileBlocking { .. } => {
                    !u.held.is_empty()
                }
                Talent::AspdWhileUnblocked { .. } => u.held.is_empty(),
                _ => true,
            };
            let present = u.buffs.iter().any(|b| b.key == key);
            if on && !present {
                let m = match talent {
                    Talent::WhileDeployed { mods: m, .. }
                    | Talent::WhileBlocking { mods: m, .. } => mods(m),
                    Talent::AspdWhileUnblocked { aspd, .. } => json!({"aspd":aspd}),
                    Talent::DefWhileBlocking { percent, .. } => json!({"defPct":percent}),
                    _ => unreachable!(),
                };
                u.put(Buff::new(key, m));
            } else if !on && present {
                u.remove(key);
            }
        }
    }

    fn is_aura(t: &Talent) -> bool {
        matches!(
            t,
            Talent::ProtectAura { .. }
                | Talent::DefenseAura { .. }
                | Talent::SkillDefenseAura { .. }
        )
    }

    /// Talents are fixed at creation, including for late bench arrivals.
    pub(super) fn install_talent_auras(&mut self, i: usize) {
        let Some(content) = &self.actors[i].op else { return };
        if content.talents.iter().any(|t| matches!(t, Talent::ProtectAura { .. })) {
            // Its share follows the HP of the unit sheltered.
            self.hold_aura_on(i, hooks::Watch::ALLIES | hooks::Watch::HEALTH, move |b| b.hold_talent_auras(i));
        } else if content.talents.iter().any(Self::is_aura) {
            self.hold_aura_on(i, hooks::Watch::ALLIES, move |b| b.hold_talent_auras(i));
        }
    }

    fn hold_talent_auras(&mut self, i: usize) {
        let up = self.actors[i].alive;
        let c = self.actors[i].op.clone().unwrap();
        let allies: Vec<_> =
            (0..self.n_ops + self.added_allies.len()).map(|slot| self.ally_at(slot)).collect();
        for t in &c.talents {
            let (key, range, stat, amount, casting) = match t {
                Talent::ProtectAura { .. } => {
                    self.lease_strongest_by(
                        allies.iter().copied(),
                        "protect",
                        i,
                        |b, j| {
                            let a = &b.actors[j];
                            // The tile is checked before reading target stats.
                            let covered = up
                                && a.alive
                                && a.op.is_some()
                                && !a.hidden
                                && !a.device
                                && b.body_in_current_range(i, j)
                                && (j == i || !a.is_isolated());
                            covered.then(|| t.protect_aura(a.hp_ratio())).flatten().map(|(v, _)| v)
                        },
                        |b, j, _| mods(&t.protect_aura(b.actors[j].hp_ratio()).unwrap().1),
                    );
                    continue;
                }
                Talent::DefenseAura { key, range, defense } => (key, range, "defFlat", *defense, false),
                Talent::SkillDefenseAura { key, range, percent } => (key, range, "defPct", *percent, true),
                _ => continue,
            };
            self.lease_strongest(
                allies.iter().copied(),
                key,
                i,
                amount,
                |b, j| {
                    let a = &b.actors[j];
                    up && i != j
                        && a.alive
                        && a.op.as_ref().is_some_and(|op| {
                            casting || matches!(op.profession.as_str(), "PIONEER" | "WARRIOR")
                        })
                        && (!casting || b.actors[i].active)
                        && b.inside_range(i, j, range)
                },
                |_, _| json!({(stat): amount}),
            );
        }
    }

    /// Give SP: apply the requested lock and event options, then fill charges. Returns the SP gained.
    pub fn gain_skill_points(
        &mut self,
        i: usize,
        mut amount: f64,
        source: SpSource,
        options: SpGainOptions,
    ) -> f64 {
        let a = &self.actors[i];
        let Some(content) = a.op.clone() else {
            return 0.;
        };
        let Some(skill) = &content.skill else {
            return 0.;
        };
        // No SP while the skill is in effect: a timed skill while it lasts, any skill while its cast runs. A
        // replacement skill that is only registered and waiting for the attack still recovers SP. Its attack
        // modifier is consumed on the strike, but the lock lasts until the cast's recovery ends.
        let locked = ((a.cast_live
            && (skill.replacement.is_some() || timed_sequence(skill, a.interval())))
            || (a.active
                && (matches!(
                    skill.kind,
                    SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                ) || skill.replacement.is_some()
                    || a.cast_live)))
            && !skill
                .cast
                .as_ref()
                .is_ok_and(|cast| cast.sp_while_affecting);
        if skill.kind == SkillKind::Passive || !(amount > 0.) || (!options.ignore_lock && locked) {
            return 0.;
        }
        if (!options.ignore_lock && a.flag(Flag::NoSp))
            || (a.charges >= skill.charges
                && (a.sp == a.sp_cost(skill)
                    || (source == SpSource::Time && a.sp > a.sp_cost(skill))))
        {
            return 0.;
        }
        if !options.silent {
            self.on_sp_gain(i, &mut amount, source, skill);
        }
        let a = &mut self.actors[i];
        let cost = a.sp_cost(skill);
        if !amount.is_finite() || amount <= 0. || cost <= 0. {
            return 0.;
        }
        if !a.active
            && content
                .sp_recovery_condition
                .is_some_and(|can_recover| !can_recover(&a.content))
        {
            return 0.;
        }
        // Only recovery over time leaves an overfull bar alone. Any other gain clamps it to the cost.
        if a.charges >= skill.charges && a.sp >= cost {
            if source != SpSource::Time {
                a.sp = cost;
            }
            return 0.;
        }
        a.sp += amount;
        a.normalize_sp(skill);
        if a.charges >= skill.charges {
            a.sp = cost;
        }
        amount
    }

    /// Ignores the cooldown of automatic operation.
    pub fn skill_ready(&self, i: usize) -> bool {
        let a = &self.actors[i];
        a.charges > 0
            && a.op
                .as_ref()
                .and_then(|c| c.skill.as_ref())
                .is_some_and(|k| k.kind != SkillKind::Passive)
    }

    /// Add one stored charge. A full set of charges also fills the displayed SP.
    pub fn add_skill_charge(&mut self, i: usize) {
        let a = &mut self.actors[i];
        if a.casting {
            a.cast_refund += 1;
            return;
        }
        if let Some(k) = a.op.as_ref().and_then(|u| u.skill.as_ref()) {
            a.charges = (a.charges + 1).min(k.charges);
            if a.charges == k.charges {
                a.sp = a.sp_cost(k);
            }
        }
    }

    pub fn auto_skill_ready(&self, i: usize) -> bool {
        let a = &self.actors[i];
        a.alive
            && !a.hidden
            && a.op
                .as_ref()
                .and_then(|c| c.skill.as_ref())
                .is_some_and(|k| a.ready(k, self.time(), false))
    }

    /// Spend rounds and optionally announce the use to ammo listeners. The caller determines when the
    /// cast ends.
    pub fn spend_skill_ammo(
        &mut self,
        i: usize,
        count: usize,
        announce: Option<&SkillContent>,
    ) -> bool {
        self.actors[i].ammo = self.actors[i].ammo.saturating_sub(count);
        if let Some(skill) = announce {
            self.emit_ammo_used(i, self.actors[i].ammo, skill);
        }
        self.actors[i].ammo == 0
    }

    /// Announce spent ammo. The remaining rounds may come from the stopped skill's volley.
    pub fn emit_ammo_used(&mut self, i: usize, left: usize, skill: &SkillContent) {
        self.on_ammo_used(i, left as u32, skill);
    }

    /// An explicit stop: the stopped-only effect runs before cleanup.
    pub fn stop_skill(&mut self, i: usize) {
        let a = &self.actors[i];
        if a.active
            && a.op
                .as_ref()
                .and_then(|c| c.skill.as_ref())
                .is_some_and(|k| k.kind != SkillKind::Passive)
        {
            self.finish_skill(i, SkillEndMode::Stopped);
        }
    }

    pub fn synced_heal_target(&mut self, healer: usize, target: usize) -> Option<f64> {
        self.needs_ally_heal(healer, target)
            .then(|| self.actors[target].hp_ratio())
    }

    /// For kits with their own trigger: activate the skill if it is ready.
    pub fn activate_ready_skill(&mut self, i: usize, mode: SkillActivation) -> bool {
        let Some(content) = self.actors[i].op.clone() else {
            return false;
        };
        let Some(skill) = &content.skill else {
            return false;
        };
        let now = self.time();
        let eligible = match mode {
            SkillActivation::StoredCharge => {
                let actor = &self.actors[i];
                actor.alive
                    && self.skill_ready(i)
                    && !(actor.active
                        && matches!(
                            skill.kind,
                            SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                        ))
            }
            SkillActivation::DefaultTrigger => {
                let actor = &self.actors[i];
                actor.skill_trigger(skill).0 == SkillTrigger::Default
                    && actor.alive
                    && !actor.hidden
                    && actor.ready(skill, now, false)
                    && self.default_condition(i, skill, None)
            }
            SkillActivation::Explicit => self.actors[i].ready(skill, now, false),
            SkillActivation::IgnoreSilence => {
                let actor = &self.actors[i];
                actor.alive && !actor.hidden && actor.ready(skill, now, true)
            }
            SkillActivation::Remote => {
                let actor = &self.actors[i];
                actor.alive
                    && actor.can_act()
                    && !actor.flag(Flag::Silence)
                    && actor.charges > 0
                    && !(actor.active
                        && matches!(
                            skill.kind,
                            SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                        ))
            }
            SkillActivation::Prepare(prepare) => {
                let actor = &mut self.actors[i];
                actor.charges > 0
                    && !actor.active
                    && prepare(actor)
                    && actor.ready(skill, now, false)
            }
        };
        eligible && self.activate(i, skill)
    }

    pub(super) fn activate(&mut self, i: usize, k: &SkillContent) -> bool {
        // The previous cast is still in its begin animation or waiting for its effect to fire.
        if self.actors[i].begin_left > 0. || self.actors[i].spell_pending {
            return false;
        }
        if k.requires_free_summon_tile && self.free_summon_tiles(i).next().is_none() {
            return false;
        }
        let mut cancel = false;
        self.on_before_skill_activate(i, k, &mut cancel);
        if cancel {
            return false;
        }
        let u = &mut self.actors[i];
        // a registered replacement paid its charge when it registered
        if k.kind != SkillKind::Passive && u.charges == 0 && !u.replacing {
            return false;
        }
        let mut wait = 0.;
        if k.kind != SkillKind::Passive {
            let cast = match &k.cast {
                Ok(cast) => cast,
                Err(reason) => {
                    self.fault.get_or_insert_with(|| reason.clone());
                    return false;
                }
            };
            // Most skills can open while the owner still plays its entrance
            if self.actors[i].is_entering() {
                match cast.during_born {
                    Some(true) => {}
                    Some(false) => return false,
                    None => {
                        let reason = format!("no record of whether skill {} can open during the entrance", k.id);
                        self.fault.get_or_insert(reason);
                        return false;
                    }
                }
            }
            // The skill's ability must be off cooldown.
            if self.time() < self.actors[i].skill_ready_at - 1e-9 {
                return false;
            }
            // Entering the skill state interrupts the normal attack.
            if cast.switch {
                self.interrupt_attack_for_skill(i);
                // It ends the entrance at once, but only an entrance that runs out starts what waits for its
                // end, so that never comes for this deployment.
                self.actors[i].entrance = 0;
                self.actors[i].buff_seq.bump(self.actors[i].is_enemy());
            }
            // the chant, then the begin animation (only a SKILL-state cast has one)
            wait = cast.chant + k.begin_anim;
        }
        let u = &mut self.actors[i];
        // Accept the trigger immediately. The skill itself
        // starts only after the wait.
        if wait > 0. {
            u.begin_left = wait;
            u.begin_tick = self.tick;
            self.begin_pending = true;
            return true;
        }
        self.start_cast(i, k)
    }

    /// The skill's root ability starts: it holds SKILL from now and its cooldown runs from now.
    fn start_cast(&mut self, i: usize, k: &SkillContent) -> bool {
        let Some(cast) = k
            .cast
            .as_ref()
            .ok()
            .filter(|_| k.kind != SkillKind::Passive)
        else {
            return self.cast_skill(i, k);
        };
        let now = self.time();
        let tick = self.tick;
        let hold = |u: &mut Actor, interval: f64| {
            let end = cast.hold.end(interval);
            // The cast holds the skill state, then its escape time.
            if cast.switch {
                u.skill_hold = if end.exit {
                    end.seconds
                } else {
                    end.seconds + cast.escape
                };
                u.hold_tick = tick;
            }
            // With `reset_cd` the ability is ready again at the cast's end; otherwise its cooldown runs on past a
            // clip that played shorter than it.
            u.skill_ready_at = if end.seconds.is_finite() {
                now + end.seconds
                    + if cast.reset_cd {
                        0.
                    } else {
                        cast.hold.cooldown_past_cast(interval)
                    }
            } else {
                f64::NEG_INFINITY
            };
        };
        let before = self.actors[i].interval();
        hold(&mut self.actors[i], before);
        let u = &mut self.actors[i];
        u.cast_live = true;
        u.cast_serial = u.cast_serial.wrapping_add(1);
        u.cast_shots.clear();
        let serial = u.cast_serial;
        let cast_ok = self.cast_skill(i, k);
        // The skill's buffs are on before the clip takes its playback rate: the hold and the cooldown use the
        // attack interval after those buffs, as the spell delay does.
        let after = self.actors[i].interval();
        let u = &mut self.actors[i];
        let held =
            !cast.switch || (u.hold_tick == tick && u.skill_hold.is_finite() && u.skill_hold > 0.);
        if cast_ok
            && (after - before).abs() > 1e-12
            && held
            && cast.hold.end(before).seconds.is_finite()
        {
            hold(u, after);
        }
        // the root ability finishes when its hold ends, never before its spell (the spell is part of its cast)
        let u = &self.actors[i];
        if u.cast_live && u.cast_serial == serial {
            let end = cast.hold.end(after).seconds;
            if end.is_finite() {
                // Non-switching replacement abilities do not hold SKILL. Their
                // animated root still casts for the scaled clip, including the
                // part after the attack event. Registration alone never enters here.
                let full = self.full_charge_clip(i, &k.id);
                let swing = k
                    .replacement
                    .and(cast.hit.as_ref())
                    .map(|hit| full.map_or_else(|| hit.clone(), |clip| hit.clone().with_clip(clip)))
                    .and_then(|hit| hit.swing(after))
                    .unwrap_or(0.);
                // A fixed pre-delay says nothing about the clip's length.
                // The attack still occupies its full clip.
                let attack = if k.replacement.is_some() && k.attack.enabled {
                    u.op.as_ref()
                        .and_then(|c| c.attack_windup.as_ref())
                        .and_then(|w| w.skills.iter().find(|(id, _)| *id == k.id))
                        .and_then(|(_, t)| *t)
                        .map(|t| full.map_or(t, |clip| t.with_clip(clip)))
                        .map_or(0., |t| t.swing(after, u.slow_down()).1)
                } else {
                    0.
                };
                let finish = end.max(self.spell_delay(i, k)).max(swing).max(attack);
                if finish <= 1e-9 {
                    self.finish_cast(i, CastFinish::Done);
                } else {
                    self.after_effect(finish, false, move |b| b.finish_cast_after_shots(i, serial));
                }
            }
        }
        cast_ok
    }

    /// The clip the skill's ability plays instead of its own in a cast that began with every charge stored.
    pub(super) fn full_charge_clip(&self, i: usize, skill: &str) -> Option<(f64, f64)> {
        simcore_model::skill_cast_state::full_charge_clip(skill).filter(|_| self.actors[i].charged_cast)
    }

    /// The live cast of `i` does not finish while `shot` flies.
    pub fn cast_waits_for_shot(&mut self, i: usize, shot: u64) {
        if self.actors[i].cast_live {
            self.actors[i].cast_shots.push(shot);
        }
    }

    /// The cast's clip is over. It first waits, still holding the skill state, while a shot it waits for
    /// flies, and then finishes.
    fn finish_cast_after_shots(&mut self, i: usize, serial: u32) {
        let dt = self.dt();
        if self.actors[i].cast_serial != serial {
            return;
        }
        let waits = &self.actors[i].cast_shots;
        if !self.shots.iter().any(|shot| waits.contains(&shot.id())) {
            self.finish_cast(i, CastFinish::Done);
            return;
        }
        let cast = self.actors[i]
            .op
            .as_ref()
            .and_then(|c| c.skill.as_ref())
            .and_then(|k| k.cast.as_ref().ok())
            .map(|cast| (cast.switch, cast.escape));
        let tick = self.tick;
        let u = &mut self.actors[i];
        if let Some((true, escape)) = cast
            && u.skill_hold > 0.
        {
            u.skill_hold = u.skill_hold.max(escape + dt);
            u.hold_tick = tick;
        }
        self.after_effect(self.dt(), false, move |b| {
            b.finish_cast_after_shots(i, serial)
        });
    }

    /// The skill's cast finishes: done, interrupted, or with no target at its spell. With `reset_cd`, or
    /// with no target, the ability is ready now; otherwise its cooldown runs on from the cast's start. The
    /// skill ends with its cast unless it is still in effect: an instant skill ends here, and so does any
    /// skill whose spell never came (interrupted before it, or no target at it) or whose cast lasted its
    /// whole duration.
    pub(super) fn finish_cast(&mut self, i: usize, how: CastFinish) {
        if !self.actors[i].cast_live {
            return;
        }
        self.actors[i].cast_live = false;
        let Some(content) = self.actors[i].op.clone() else {
            return;
        };
        let Some(k) = content.skill.as_ref() else {
            return;
        };
        let Ok(cast) = k.cast.as_ref() else { return };
        let now = self.time();
        let a = &mut self.actors[i];
        let no_spell = a.spell_pending;
        a.spell_pending = false;
        match how {
            CastFinish::Done => {}
            CastFinish::Interrupted => {
                a.skill_hold = 0.;
                if cast.reset_cd {
                    a.skill_ready_at = now;
                }
            }
            CastFinish::NoTarget => {
                if cast.switch && a.skill_hold > 0. {
                    a.skill_hold = cast.escape;
                }
                a.skill_ready_at = now;
            }
        }
        let whole = !cast.hold.end(a.interval()).seconds.is_finite();
        // A skill attack stays in effect after its hit: the end of its clip, not its first hit, ends the cast.
        let instant = matches!(k.kind, SkillKind::Instant | SkillKind::Charges)
            && (!k.attack.enabled || spell_strikes(k));
        if (spell_strikes(k) || k.replacement.is_some() || timed_sequence(k, a.interval()))
            && !cast.sp_while_affecting
            && how == CastFinish::Done
        {
            a.last_spell_end = Some(self.tick);
        }
        let ends = instant
            || match how {
                CastFinish::Done => false,
                // A channelled skill has no duration of its own left once its cast is interrupted.
                CastFinish::Interrupted => no_spell || whole || k.channelled,
                // the root ability ended without its spell: nothing of it is affecting
                CastFinish::NoTarget => true,
            };
        if ends && a.alive {
            self.end_skill(i);
        }
    }

    /// During the opening animation the unit cannot attack. Death,
    /// withdrawal or disabling control cancels the cast without
    /// spending SP. SP and attack cooldown keep recovering, and
    /// silence alone does not interrupt this wait.
    pub(super) fn begin_pass(&mut self) {
        // nothing can be in a begin animation unless one was entered since the last scan found none
        if !self.begin_pending {
            return;
        }
        let dt = self.dt();
        for slot in 0..self.n_ops + self.added_allies.len() {
            let i = self.ally_at(slot);
            if self.actors[i].begin_left <= 0. {
                continue;
            }
            let a = &self.actors[i];
            if !a.alive || !a.can_act() {
                self.actors[i].begin_left = 0.;
                continue;
            }
            // entered this tick (a hit, a cast before an attack, the poll): it first runs down on the next one
            if self.actors[i].begin_tick == self.tick {
                continue;
            }
            let left = self.actors[i].begin_left - dt;
            if left > 1e-9 {
                self.actors[i].begin_left = left;
                continue;
            }
            self.actors[i].begin_left = 0.;
            let Some(content) = self.actors[i].op.clone() else {
                continue;
            };
            let Some(k) = content.skill.as_ref() else {
                continue;
            };
            let a = &self.actors[i];
            if a.charges == 0
                || (a.active
                    && matches!(
                        k.kind,
                        SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                    ))
            {
                continue;
            }
            self.start_cast(i, k);
        }
        // still pending if any unit is in one (entered meanwhile included)
        let pending = self.allies().any(|(_, a)| a.begin_left > 0.);
        self.begin_pending = pending;
    }

    fn cast_skill(&mut self, i: usize, k: &SkillContent) -> bool {
        let time = self.time();
        let tick = self.tick;
        let u = &mut self.actors[i];
        u.skill_casts += 1;
        u.skill_tick = tick;
        u.fields.presence.set_active(true);
        match k.kind {
            SkillKind::Duration => {
                u.fields.time_left = k.duration.max(0.01);
                u.ammo = 0;
            }
            SkillKind::Ammo => {
                u.fields.time_left = if k.duration > 0. {
                    k.duration
                } else {
                    f64::INFINITY
                };
                u.ammo = k.ammo.max(1);
            }
            SkillKind::Toggle => {
                u.fields.time_left = f64::INFINITY;
                u.ammo = 0;
            }
            _ => {}
        }
        // Official polls have their own ten-poll lock; the operation cooldown governs other rules.
        if k.manual
            && k.kind != SkillKind::Passive
            && (self.lead_in == 0. || u.skill_trigger(k).0 != SkillTrigger::Official)
        {
            u.op_ready = time + AUTO_OP_COOLDOWN;
        }
        if !k.mods.is_empty() {
            u.put(Buff::new(&format!("skill:{}", i + 1), mods(&k.mods)));
        }
        if k.range.is_some() || k.range_extend.is_some() || k.no_range_extend {
            self.refresh_range(i);
        }
        // Run the opening action first. Defer an immediate
        // skill end and any charge refund until after the
        // initial SP spend and successful activation effects.
        {
            let u = &mut self.actors[i];
            if !u.replacing {
                judge_charge(u, k);
            }
            u.casting = true;
            u.cast_end = None;
            u.cast_refund = 0;
            u.spell_targets.clear();
            u.locked_strike = None;
        }
        if !simcore_model::skill_cast_state::mode_on_spell(&k.id)
            && let Some((mode, _)) = simcore_model::skill_cast_state::skill_modes(&k.id)
        {
            self.switch_attack_mode(i, mode);
            if let Some((delay, next)) = simcore_model::skill_cast_state::timed_mode(&k.id) {
                let a = &self.actors[i];
                let owner = (a.seq, a.skill_casts);
                self.after_effect(delay, false, move |b| {
                    let a = &b.actors[i];
                    if a.alive
                        && a.active
                        && a.attack_mode == mode
                        && owner == (a.seq, a.skill_casts)
                    {
                        b.switch_attack_mode(i, next);
                    }
                });
            }
        }
        self.on_skill_open(i, k);
        for action in &k.start {
            self.skill_action(i, action);
        }
        // Targets taken at the start of the cast are not selected again at the spell.
        // Keep these separate from the kit's secondary abilities.
        if spell_strikes(k)
            && k.cast.as_ref().is_ok_and(|cast| {
                cast.targets == simcore_model::unit_content::SpellTargets::AtStart
            })
        {
            let (mut targets, melee) = self.target_selection(i);
            self.select_attack_targets(i, &mut targets);
            self.actors[i].locked_strike =
                Some((self.snapshot_targets(i, &targets).targets, melee));
        }
        self.open_spell(i, k);
        self.actors[i].casting = false;
        // Spend SP between the opening actions and the successful activation
        // effects. An opening action that emptied the bar leaves zero.
        // a registered replacement spent its SP and announced its use when it registered
        let registered = std::mem::take(&mut self.actors[i].replacing);
        if k.kind != SkillKind::Passive && !registered {
            spend_charge(&mut self.actors[i], k);
        }
        if k.kind != SkillKind::Passive && !k.no_events && !registered {
            self.on_skill_start(i, k);
        }
        for _ in 0..std::mem::take(&mut self.actors[i].cast_refund) {
            self.add_skill_charge(i);
        }
        // the spell came at the cast's start (no pre-delay): its strike after the start (skill_spell)
        if spell_strikes(k) && !self.actors[i].spell_pending && self.actors[i].cast_end.is_none() {
            self.spell_strike(i);
        }
        if let Some(stopped) = self.actors[i].cast_end.take() {
            self.finish_skill(
                i,
                if stopped {
                    SkillEndMode::Stopped
                } else {
                    SkillEndMode::Normal
                },
            );
        }
        if matches!(k.kind, SkillKind::Instant | SkillKind::Charges) && !k.attack.enabled {
            // with a root ability the skill ends when it finishes (finish_cast)
            if !self.actors[i].cast_live {
                self.end_skill(i);
            }
            let a = &mut self.actors[i];
            if (!a.active || a.cast_live) && !self.before_attack && a.alive && a.interval() > 0. {
                a.wait_for_next_skill_attack(time);
            }
        }
        true
    }
    /// A replacement skill registers on the tick: its SP goes now, its use is announced now, and its
    /// ability waits to take the next attack.
    pub(super) fn register_replacement(&mut self, i: usize, k: &SkillContent) {
        let u = &mut self.actors[i];
        judge_charge(u, k);
        spend_charge(u, k);
        u.replacing = true;
        if !k.no_events {
            self.on_skill_start(i, k);
        }
    }

    /// A replacement skill's ability found no target when its spell came, so it finishes before the spell.
    /// Its cooldown and the attack's are cleared, and some skills get the spent SP back.
    pub fn replacement_found_no_target(&mut self, i: usize) {
        let Some(content) = self.actors[i].op.clone() else {
            return;
        };
        let Some(k) = content.skill.as_ref() else {
            return;
        };
        let Some(r) = k.replacement else { return };
        if self.actors[i].cast_live {
            self.finish_cast(i, CastFinish::NoTarget);
        }
        self.actors[i].set_kit_cooldown(0.);
        if r.recover_sp_if_target_dead {
            self.add_skill_charge(i);
        }
    }

    /// The spell of a skill that picks its targets as it comes found none. The cast finishes before its
    /// spell: the skill state ends with its escape time, the cooldown clears and the skill ends. With
    /// `recover_sp` its SP comes back.
    pub fn spell_found_no_target(&mut self, i: usize) {
        let Some(content) = self.actors[i].op.clone() else {
            return;
        };
        let Some(k) = content.skill.as_ref() else {
            return;
        };
        let recover = k.cast.as_ref().is_ok_and(|cast| cast.recover_sp);
        if self.actors[i].cast_live {
            self.finish_cast(i, CastFinish::NoTarget);
        } else {
            self.actors[i].skill_ready_at = self.time();
            if k.kind == SkillKind::Duration {
                self.end_skill(i);
            }
        }
        if recover {
            self.add_skill_charge(i);
        }
    }

    /// A skill action (SkillContent::start at the cast's start, SkillContent::spell on the spell).
    fn skill_action(&mut self, i: usize, action: &SkillStart) {
        match action {
            SkillStart::LoseHp(ratio) => self.lose_hp_share(i, *ratio),
            SkillStart::ChainRecovery { duration, heal } => self.recovery_cast(i, *duration, *heal),
            SkillStart::RangeArts {
                range,
                scale,
                hits,
                stun,
            } => {
                let js = self.enemies_in_grid(
                    i,
                    Some(range),
                    targeting::Aim {
                        can_hit_fly: true,
                        ..Default::default()
                    },
                );
                for j in js {
                    for _ in 0..*hits {
                        if self.actors[j].alive {
                            self.damage_non_attack(
                                i,
                                j,
                                DamageType::Arts,
                                self.actors[i].s.atk * scale,
                            );
                        }
                    }
                    if *stun > 0. && self.actors[j].alive {
                        self.status(i, j, Status::Stun, *stun);
                    }
                }
            }
            SkillStart::Dp(v) => self.add_dp(i, *v),
            SkillStart::SelfStatus(s) => {
                self.status(i, i, s.status, s.duration);
            }
            SkillStart::StatusInRange(s) => {
                let all = targeting::Aim {
                    can_hit_fly: true,
                    ..Default::default()
                };
                for j in self.enemies_in_grid(i, None, all) {
                    self.status(i, j, s.status, s.duration);
                }
            }
            SkillStart::StatusInGrid {
                status,
                range,
                ground_only,
            } => {
                let aim = targeting::Aim {
                    can_hit_fly: !ground_only,
                    ground_only: *ground_only,
                    ..Default::default()
                };
                for j in self.enemies_in_grid(i, Some(range), aim) {
                    self.status(i, j, status.status, status.duration);
                }
            }
            SkillStart::Spirit(skill) => self.spawn_unit_spirit(i, *skill),
        }
    }

    /// The spell comes at once, or after the pre-delay. Everything else happened at the start of the cast:
    /// the SP was spent and the skill started. A stun or death in the pre-delay interrupts it.
    fn open_spell(&mut self, i: usize, k: &SkillContent) {
        let delay = self.spell_delay(i, k);
        if delay <= 1e-9 {
            self.skill_spell(i, k);
            return;
        }
        let u = &mut self.actors[i];
        u.spell_serial = u.spell_serial.wrapping_add(1);
        u.spell_pending = true;
        let serial = u.spell_serial;
        let id = k.id.clone();
        self.after_effect(delay, false, move |b| b.land_spell(i, serial, &id));
    }

    /// Seconds from the cast's start to its spell.
    fn spell_delay(&self, i: usize, k: &SkillContent) -> f64 {
        let Some(cast) = k
            .cast
            .as_ref()
            .ok()
            .filter(|_| k.kind != SkillKind::Passive)
        else {
            return 0.;
        };
        // A cast that takes the place of an attack is that attack, so the attack wind-up already carries its
        // delay. A replacement ability that is no attack lands its spell on its own attack event.
        if self.before_attack
            && !cast.switch
            && !(k.replacement.is_some() && !k.attack.enabled)
            && !simcore_model::skill_cast_state::mode_on_spell(&k.id)
        {
            return 0.;
        }
        cast.hit
            .as_ref()
            .map_or(0., |hit| f64::from(hit.delay(self.frame(), self.actors[i].interval())) * self.dt())
    }

    /// The pre-delay of cast `serial` ends: its spell comes unless the ability was interrupted.
    fn land_spell(&mut self, i: usize, serial: u32, id: &str) {
        let a = &mut self.actors[i];
        if !a.spell_pending || a.spell_serial != serial {
            return;
        }
        a.spell_pending = false;
        if !a.alive {
            return;
        }
        let Some(content) = a.op.clone() else { return };
        let Some(k) = content.skill.as_ref().filter(|k| k.id == id) else {
            return;
        };
        self.skill_spell(i, k);
    }

    /// The spell: the kit's spell (on_skill_spell), then SkillContent::spell, then the skill's own attack when that is
    /// what the root ability does (spell_strikes).
    pub(super) fn skill_spell(&mut self, i: usize, k: &SkillContent) {
        if self.actors[i].active
            && simcore_model::skill_cast_state::mode_on_spell(&k.id)
            && let Some((mode, _)) = simcore_model::skill_cast_state::skill_modes(&k.id)
        {
            self.switch_attack_mode(i, mode);
        }
        self.on_skill_spell(i, k);
        for action in &k.spell {
            if !self.actors[i].alive {
                return;
            }
            self.skill_action(i, action);
        }
        // a spell at the cast's start strikes once the start has run (cast_skill)
        if spell_strikes(k) && !self.actors[i].casting {
            self.spell_strike(i);
        }
    }

    /// The skill attack strikes when the spell comes, inside the skill state that holds the normal attack,
    /// and leaves the normal attack's cooldown as it was. If it takes its targets at the spell and finds
    /// none, the cast finishes without a strike; targets taken at the start are not checked again. It can
    /// still fire at the input position if configured. The skill ends with the clip.
    fn spell_strike(&mut self, i: usize) {
        if !self.actors[i].alive || !self.actors[i].active {
            return;
        }
        let locked = self.actors[i].locked_strike.take();
        let preselected = locked.is_some();
        let input = locked
            .as_ref()
            .and_then(|(list, _)| list.first().map(|t| t.position));
        let (targets, melee) = match locked {
            Some((list, melee)) => {
                // Targets that died or were redeployed are skipped without filling the gaps.
                let live = list
                    .into_iter()
                    .filter_map(|t| {
                        let a = &self.actors[t.actor];
                        (a.alive && a.seq == t.deployment).then_some(t.actor)
                    })
                    .collect();
                (live, melee)
            }
            None => self.target_selection(i),
        };
        if targets.is_empty() {
            if let Some(point) = input {
                self.spell_at_input_position(i, point);
                return;
            }
            let picks_now = self.actors[i]
                .op
                .as_ref()
                .and_then(|c| c.skill.as_ref())
                .and_then(|k| k.cast.as_ref().ok())
                .is_some_and(|cast| {
                    cast.targets != simcore_model::unit_content::SpellTargets::AtStart
                        && !cast.allow_no_target
                });
            if picks_now {
                self.spell_found_no_target(i);
            }
            return;
        }
        let cd = self.actors[i].cd;
        self.perform_ally_attack(i, targets, melee, preselected);
        self.actors[i].cd = cd;
    }

    /// The targets the cast took at its start for its spell (SpellTargets::AtStart).
    pub fn spell_targets(&self, i: usize) -> Vec<usize> {
        self.actors[i].spell_targets.clone()
    }

    /// Set at the cast's start by a kit whose spell takes its targets then.
    pub fn set_spell_targets(&mut self, i: usize, targets: Vec<usize>) {
        self.actors[i].spell_targets = targets;
    }

    /// Keep the active skill's remaining time at or above the supplied duration.
    pub fn hold_active_skill_time(&mut self, i: usize, duration: f64) {
        let actor = &mut self.actors[i];
        if actor.active {
            actor.fields.time_left = actor.time_left.max(duration);
        }
    }

    pub fn end_skill(&mut self, i: usize) {
        self.finish_skill(i, SkillEndMode::Normal);
    }

    fn finish_skill(&mut self, i: usize, mode: SkillEndMode) {
        if !self.actors[i].active {
            return;
        }
        // inside the cast action: after the spend (activate)
        if self.actors[i].casting {
            let a = &mut self.actors[i];
            a.cast_end = a.cast_end.or(Some(mode == SkillEndMode::Stopped));
            return;
        }
        self.actors[i].fields.presence.set_active(false);
        self.actors[i].fields.time_left = 0.;
        self.actors[i].ammo = 0;
        self.actors[i].last_round = false;
        if self.actors[i].skill_hold.is_infinite() {
            // a cast held for the whole skill ends with it, then waits its escape time
            let escape = self.actors[i]
                .op
                .as_ref()
                .and_then(|c| c.skill.as_ref())
                .and_then(|k| k.cast.as_ref().ok())
                .map_or(0., |cast| cast.escape);
            self.actors[i].skill_hold = escape;
        }
        let cast = self.actors[i].skill_casts;
        if mode == SkillEndMode::Stopped {
            self.on_skill_stopped(i);
            if self.actors[i].active || self.actors[i].skill_casts != cast {
                return;
            }
        }
        self.on_before_skill_cleanup(i);
        if self.actors[i].active || self.actors[i].skill_casts != cast {
            return;
        }
        let c = self.actors[i].op.clone().unwrap();
        if let Some((_, Some(mode))) = c
            .skill
            .as_ref()
            .and_then(|k| simcore_model::skill_cast_state::skill_modes(&k.id))
        {
            self.switch_attack_mode(i, mode);
        }
        let emits = c.skill.as_ref().is_some_and(|k| !k.no_events);
        let mut rng = self.rng;
        let refunds = self.owner_effects(i).and_then(|(effects, local)| {
            effects
                .seat_state
                .get::<SkillEndSp>()
                .filter(|_| {
                    let actor = &self.actors[i];
                    emits && actor.alive && (actor.is_operator() || actor.is_map_unit())
                })
                .map(|hook| hook.on_skill_end(local, effects.layers.live(&hook.bond), &mut rng))
        });
        self.rng = rng;
        let a = &mut self.actors[i];
        a.remove(&format!("skill:{}", i + 1));
        if c.skill
            .as_ref()
            .is_some_and(|k| k.range.is_some() || k.range_extend.is_some() || k.no_range_extend)
        {
            self.refresh_range(i);
        }
        if let Some(gains) = refunds {
            for sp in gains {
                self.gain_skill_points(i, sp, SpSource::Bond, SpGainOptions::IGNORE_LOCK);
            }
        }
        for t in &c.talents {
            if let Talent::HealOnSkillEnd { ratio } = t {
                self.heal_with_options(i, i, self.actors[i].s.hp * ratio, HealOptions::SELF);
            }
        }
        self.on_skill_end(i, emits);
    }
}
