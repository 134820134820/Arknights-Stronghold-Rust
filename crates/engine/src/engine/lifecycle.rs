use super::*;

enum OperatorExit {
    Killed,
    CarriedDown,
    Retreat {
        permanent: bool,
        reason: DeathReason,
    },
}

/// A revive card: the operator's next deployment has no redeploy time and no cost. The seat's
/// deployment poll brings the operator back; the next spawn spends the card, whatever brings it.
#[derive(Debug, Default)]
struct RebornCard {
    pending: bool,
    spent_by: Option<u32>,
}

impl Actor {
    /// The waiting operator holds an unspent revive card: its next deployment is
    /// immediate and free.
    pub fn has_reborn_card(&self) -> bool {
        self.content
            .get::<RebornCard>()
            .is_some_and(|card| card.pending)
    }

    /// The current deployment spent a revive card.
    pub fn revived_by_card(&self) -> bool {
        self.content
            .get::<RebornCard>()
            .is_some_and(|card| card.spent_by == Some(self.seq))
    }

    pub(super) fn spend_reborn_card(&mut self) {
        let seq = self.seq;
        if let Some(card) = self.fields.content.get_mut::<RebornCard>()
            && std::mem::take(&mut card.pending)
        {
            card.spent_by = Some(seq);
        }
    }
}

impl Battle {
    /// Strongest-wins effect under one key: the larger value holds, a weaker grant that outlasts it waits
    /// behind it and resumes when it lapses; an equal grant only extends the holder.
    pub fn apply_strongest(
        &mut self,
        j: usize,
        key: &str,
        duration: f64,
        value: f64,
        m: Value,
        source: Option<usize>,
    ) {
        if !self.actors[j].alive || !(duration > 0.) || !value.is_finite() {
            return;
        }
        let now = self.time();
        let make = |tail: Option<Box<Held>>| {
            let mut b = Buff::new(key, m.clone());
            b.left = duration;
            b.source = source;
            b.value = Some(value);
            b.tail = tail;
            b
        };
        let u = &mut self.actors[j];
        let Some(old) = u.fields.buffs.iter_mut().find(|b| b.key == key) else {
            u.put(make(None));
            return;
        };
        let old_value = old.value.unwrap_or(value);
        let (old_end, new_end) = (now + old.left, now + duration);
        if value.abs() > old_value.abs() + 1e-12 {
            // the holder waits with its own end (a grant of the new holder's source is replaced by it)
            let rest = match source {
                Some(s) => held_strip(old.tail.take(), s),
                None => old.tail.take(),
            };
            let waiting = Box::new(Held {
                value: old_value,
                until: old_end,
                mods: old.mods().clone(),
                source: old.source,
                tail: None,
            });
            let tail = if old.source.is_some() && old.source == source {
                rest
            } else {
                held_push(rest, waiting, now)
            };
            u.put(make(tail));
        } else if value.abs() < old_value.abs() - 1e-12 {
            // A shorter grant can still take over if the holder leaves early.
            let incoming = Box::new(Held {
                value,
                until: new_end,
                mods: m,
                source,
                tail: None,
            });
            old.tail = held_push(old.tail.take(), incoming, now);
        } else {
            if old.source != source {
                // the same strength from another source keeps its own end, as a waiting grant
                let incoming = Box::new(Held {
                    value,
                    until: new_end,
                    mods: m,
                    source,
                    tail: None,
                });
                old.tail = held_push(old.tail.take(), incoming, now);
            } else if duration > old.left {
                // the holder's own source refreshes it; another source never lends it its end
                u.refresh_duration(key, duration);
            }
        }
    }
    /// Withdraw this source's grants when its aura no longer applies.
    /// If it held the active effect, the strongest remaining grant takes
    /// over for its remaining duration. With no grants left, the effect ends.
    pub fn withdraw_strongest(&mut self, j: usize, key: &str, source: usize) {
        let now = self.time();
        let u = &mut self.actors[j];
        let Some(at) = u.fields.buffs.iter().position(|b| b.key == key) else {
            return;
        };
        let tail = held_strip(u.fields.buffs[at].tail.take(), source);
        if u.fields.buffs[at].source != Some(source) {
            u.fields.buffs[at].tail = tail;
            return;
        }
        let gone = u.fields.buffs.remove(at);
        // A dead unit takes no new holder.
        let alive = u.alive;
        if let Some(next) = held_take_best(tail, now + 1e-6).filter(|_| alive) {
            let mut b = Buff::new(&gone.key, next.mods.clone());
            b.left = next.until - now;
            b.source = next.source;
            b.catalogue_status = gone.catalogue_status;
            b.value = Some(next.value);
            b.tail = next.tail;
            u.put(b);
        } else {
            u.recalc();
        }
    }
    /// Status resistance sheds palsy over time. The timer, checked every frame (`interval` 0), starts once
    /// the bearer has both palsy and resistance. Its period is clamp(10 × max(0.001, 1 − resistance), 0.03,
    /// 10) s; each period takes off a stack, or ends the timer if the resistance has gone. The period is
    /// recomputed after each stack, so it follows the current resistance. `data` is the running period (0:
    /// no timer), `acc` the time since it started.
    pub(in crate::engine) fn palsy_ticker() -> BuffTicker {
        BuffTicker {
            interval: 0.,
            acc: 0.,
            data: 0.,
            tick: Self::decay_resisted_palsy,
        }
    }

    fn decay_resisted_palsy(&mut self, j: usize, _: &Buff) {
        let resistance = self.resistance(j);
        let target = &mut self.actors[j];
        let Some(palsy) = target.fields.buffs.iter_mut().find(|b| b.key == "palsy") else {
            return;
        };
        let Some(timer) = palsy.ticker.as_mut() else {
            return;
        };
        let period = |resistance: f64| (10. * (1. - resistance).max(0.001)).clamp(0.03, 10.);
        if timer.data <= 0. {
            if resistance > 0. {
                timer.data = period(resistance);
                timer.acc = 0.;
            }
            return;
        }
        timer.acc += DT;
        if timer.acc < timer.data - 1e-9 {
            return;
        }
        timer.acc -= timer.data;
        if resistance <= 0. {
            timer.data = 0.;
            return;
        }
        if palsy.stacks <= 1 {
            target.remove("palsy");
        } else {
            palsy.stacks -= 1;
            timer.data = period(resistance);
            target.recalc();
        }
    }

    /// Resistance shortens eligible statuses.
    /// When several sources grant resistance,
    /// only the strongest reduction applies.
    pub fn resistance(&self, unit: usize) -> f64 {
        self.actors[unit]
            .buffs
            .iter()
            .filter_map(|b| {
                b.mods
                    .get()
                    .and_then(|m| m["statusResistance"].as_f64())
                    .or_else(|| {
                        (b.catalogue_status && b.key == "resist")
                            .then(|| b.value.filter(|value| value.is_finite()).unwrap_or(0.5))
                    })
            })
            .fold(0., f64::max)
    }

    /// Scale the duration by the fractions remaining after status resistance and abnormal
    /// resistance. Use a minimum factor of 0.001 when advancing the timer each frame.
    pub fn resist_scale(&self, unit: usize) -> f64 {
        (1. - self.resistance(unit)).max(0.001)
    }

    /// How much longer a buff on this unit lasts than its remaining time says.
    pub(in crate::engine) fn status_time_scale(&mut self, unit: usize, resistible: bool) -> f64 {
        if !resistible {
            return 1.;
        }
        let mut scale = self.resist_scale(unit);
        self.on_status_time_scale(unit, &mut scale);
        scale.max(0.001)
    }

    /// A unit that can be neither hurt nor selected takes no status from the other side.
    pub(super) fn status_refused(&self, source: usize, j: usize) -> bool {
        let t = &self.actors[j];
        self.actors[source].enemy.is_some() != t.enemy.is_some()
            && t.flag(Flag::Invulnerable)
            && t.flag(Flag::Untargetable)
    }
    /// Apply a catalogue status. Returns whether it was applied.
    pub fn status(&mut self, source: usize, j: usize, status: Status, span: f64) -> bool {
        self.apply_status(Some(source), j, StatusEvent::new(status, span))
    }
    pub fn apply_status(&mut self, source: Option<usize>, j: usize, event: StatusEvent) -> bool {
        self.status_inner(source, j, event)
    }
    fn status_inner(&mut self, source: Option<usize>, j: usize, mut event: StatusEvent) -> bool {
        let status = event.status;
        let span = event.duration;
        if !self.actors[j].alive || !(span > 0.) {
            return false;
        }
        if source.is_some_and(|i| self.status_refused(i, j)) {
            return false;
        }
        let key = status.key();
        let immune = |name: StatusImmunity| {
            let a = &self.actors[j];
            a.enemy_immune(name) || a.op.as_ref().is_some_and(|c| c.immune.contains(&name))
        };
        if !event.force && status.immunity().is_some_and(immune) {
            return false;
        }
        if !event.force && status == Status::Sleep && self.actors[j].flag(Flag::SleepImmune) {
            return false;
        }
        let target = &self.actors[j];
        if status == Status::Levitate
            && (target.flag(Flag::Levitate)
                || ((target
                    .enemy
                    .as_ref()
                    .map_or(target.flying_ally, |e| e.flying))
                    && !target.flag(Flag::Groundbind)))
        {
            return false;
        }
        if self.unit_refuses_status(j, status) {
            return false;
        }
        let freeze_immune = immune(StatusImmunity::Freeze);
        self.on_before_status(source, j, &mut event);
        if event.cancel
            || !self.actors[j].alive
            || (event.duration.is_finite() && event.duration <= 0.)
        {
            return false;
        }
        if event.duration.is_nan() || event.duration == f64::NEG_INFINITY {
            event.duration = span;
        }
        event.status = status;
        // 抵抗 does not shorten the status here: its time runs faster while it is held (engine buff tick).
        let resistible = !event.resist_applied && event.resistible;
        if !(event.duration > 0.) {
            return false;
        }
        let enemy = self.actors[j].enemy.is_some();
        let entered = event.reenter || !self.actors[j].buffs.iter().any(|b| b.status_key() == key);
        let (m, f) = match status {
            Status::Fragile
            | Status::ElementalFragile
            | Status::ArtsFragile
            | Status::Resist
            | Status::Weaken
            | Status::Slow
            | Status::DefDown => {
                let default = if matches!(status, Status::Resist | Status::Slow) {
                    0.5
                } else if status == Status::ElementalFragile {
                    0.2 // default elemental fragility
                } else {
                    0.3
                };
                let value = event.value.unwrap_or(default);
                let mods = match status {
                    Status::Fragile => json!({"dmgTakenMul": 1.0 + value}),
                    Status::ElementalFragile => json!({"elementalTakenMul":1.0+value}),
                    Status::ArtsFragile => json!({"artsTakenMul": 1.0 + value}),
                    Status::DefDown => json!({"defMul":1.0-value.clamp(0.,1.)}),
                    Status::Slow => json!({"moveMul": 1.0 - value.clamp(0., 1.0)}),
                    Status::Weaken => json!({"atkMul": 1.0 - value.clamp(0.0, 1.0)}),
                    _ => Value::Null,
                };
                self.apply_strongest(
                    j,
                    key,
                    event.duration,
                    event.stack_as.unwrap_or(value),
                    mods,
                    source,
                );
                if let Some(buff) = self.actors[j]
                    .fields
                    .buffs
                    .iter_mut()
                    .find(|b| b.key == key)
                {
                    buff.catalogue_status = true;
                }
                self.on_status_applied(source, j, &event, entered);
                return true;
            }
            Status::Palsy => {
                self.stack_palsy(source, j, &event);
                self.on_status_applied(source, j, &event, entered);
                return true;
            }
            Status::Levitate => (
                Value::Null,
                json!({"levitate":true,"stun":true,"unblockable":true,"noDisplace":true}),
            ),
            Status::Groundbind => (
                json!({"moveMul":0}),
                json!({"groundbind":true,"noMove":true}),
            ),
            Status::Attract => (Value::Null, json!({"attract":true,"unblockable":true})),
            Status::Fear => (Value::Null, json!({"fear":true,"unblockable":true})),
            Status::Sleep => (Value::Null, json!({"sleep":true,"noBlock":true})),
            Status::Stun => (Value::Null, json!({"stun":true,"noBlock":true})),
            Status::Sluggish => (json!({"moveMul":0.2}), Value::Null),
            Status::Cold => (json!({"aspd":-30}), json!({"cold":true})),
            Status::Freeze => (
                if enemy {
                    json!({"resFlat":-15})
                } else {
                    Value::Null
                },
                json!({"freeze":true,"stun":true}),
            ),
            Status::Stealth => (Value::Null, json!({"stealth":true})),
            Status::Reveal => (Value::Null, json!({"reveal":true})),
            Status::Tremble => (Value::Null, json!({"tremble":true})),
            Status::Disarm => (Value::Null, json!({"disarm":true})),
            Status::Silence => (Value::Null, json!({"silence":true})),
            Status::Camou => (Value::Null, json!({"camou":true})),
            Status::Bind => (json!({"moveMul":0}), json!({"bind":true,"noMove":true})),
            Status::Taunt => (json!({"taunt":event.value.unwrap_or(1.0)}), Value::Null),
        };
        // Levitate and groundbind last half as long above weight 3.
        if matches!(status, Status::Levitate | Status::Groundbind) && self.actors[j].mass() > 3. {
            event.duration *= 0.5;
        }
        let duration = event.duration;
        if status == Status::Cold && !freeze_immune {
            let prev = self.actors[j]
                .buffs
                .iter()
                .find(|v| v.key == "cold" || (!enemy && v.key == "freeze"))
                .map(|v| v.left);
            if let Some(prev) = prev {
                // On an operator, cold on top of cold or freeze becomes a freeze with
                // this application's duration, and the cold ends.
                // On an enemy the longer duration is kept.
                let span = if enemy { prev.max(duration) } else { duration };
                let froze = self.status_inner(source, j, StatusEvent::new(Status::Freeze, span));
                if !self.actors[j].alive {
                    return false;
                }
                if froze {
                    self.actors[j].remove("cold");
                    return true;
                }
            }
        }
        // Different ground bind templates share a flag but have independent clocks.
        let creator_bind = status == Status::Groundbind && event.resistible;
        let buff_key = if creator_bind {
            "groundbind:resistible"
        } else {
            key
        };
        let (mut buff, existing) = match self.actors[j].buffs.iter().find(|b| b.key == buff_key) {
            Some(b) => (b.clone(), true),
            None if creator_bind => (Buff::new_status_as(buff_key, key, Value::Null), false),
            None => (Buff::new(key, Value::Null), false),
        };
        // Both applications stay, each on its own clock and shortened by 抵抗 or not on its own. The one that
        // ends last carries the status.
        if !existing
            || duration * self.status_time_scale(j, resistible)
                > buff.left * self.status_time_scale(j, buff.resistible)
        {
            buff.left = duration;
            buff.resistible = resistible;
        }
        buff.mods = m.into();
        buff.flags = f;
        buff.catalogue_status = true;
        if !existing {
            buff.source = source;
            buff.value = event.value;
        }
        if status == Status::Fear && enemy {
            let hit = self.actors[j].position();
            buff.fear = Some(fear::Stamp {
                hit,
                source: source.map_or(hit, |i| self.actors[i].position()),
            });
            self.actors[j].fear_move = None;
        }
        self.actors[j].put(buff);
        if status == Status::Attract {
            self.set_attract_point(j, event.point, source);
        }
        if matches!(
            status,
            Status::Levitate | Status::Attract | Status::Fear | Status::Sleep
        ) && enemy
        {
            self.unblock(j);
        }
        if matches!(status, Status::Stun | Status::Sleep) && !enemy {
            self.release_held(j);
        }
        self.on_status_applied(source, j, &event, entered);
        true
    }
    /// A unit knocked out inside a holder's current attack range grants that holder skill points.
    pub(super) fn death_in_range(&mut self, j: usize) {
        let victim = &self.actors[j];
        // Command replacements share the exit hook but do not count as knock-outs.
        if !victim
            .content
            .get::<effect_runtime::LayerDeathTick>()
            .is_some_and(|death| death.0 == self.tick)
            || (!victim.alive
                && victim.op.is_some()
                && victim.token.is_none()
                && victim.respawn == f64::INFINITY)
        {
            return;
        }
        let drums: Vec<_> = self
            .player_effect_rosters()
            .flat_map(|(effects, roster)| {
                effects
                    .seat_hooks::<DeathInRangeSp>()
                    .iter()
                    .map(move |&DeathInRangeSp(i, sp)| (roster.start + i, sp))
            })
            .collect();
        // The drum ignores summons of the trap, item or obstacle categories: their fall grants nothing.
        use simcore_model::token_category::{DEFAULT, category};
        if victim.token.is_some() && category(victim.key()) & DEFAULT == 0 {
            return;
        }
        for (i, sp) in drums {
            if i != j && self.actors[i].alive && self.body_in_keys(j, &self.actors[i].range_keys) {
                self.gain_skill_points(i, sp, SpSource::Talent, SpGainOptions::default());
            }
        }
    }
    /// Shop tier, inherited by summons that have an owner.
    pub fn unit_tier(&self, mut unit: usize) -> u32 {
        loop {
            let actor = &self.actors[unit];
            match actor.token {
                Some(Token {
                    owner: Some(owner), ..
                }) if owner != unit => unit = owner,
                Some(_) => return 1,
                None => return actor.op.as_ref().map_or(1, |op| op.tier),
            }
        }
    }

    pub(super) fn dispatch_death(
        &mut self,
        unit: usize,
        reason: DeathReason,
        killer: Option<usize>,
        dying: bool,
    ) {
        self.actors[unit].exit_reason = Some(reason);
        self.card_cost_deployment_event(unit, false);
        self.on_death_context(unit, reason, killer, dying);
        self.on_death(unit);
        let actor = &self.actors[unit];
        if !actor.alive && (actor.removed || actor.token.is_some_and(|token| token.removed)) {
            self.retired_owners.push(unit);
        }
    }

    pub(super) fn install_nearby_death_heal(&mut self, owner: usize) {
        let Some(op) = &self.actors[owner].op else {
            return;
        };
        if !op
            .talents
            .iter()
            .any(|t| matches!(t, Talent::HealNearbyDeath { .. }))
        {
            return;
        }
        self.hooks
            .on_death_context
            .on_owned(owner, 0, false, |b, enemy, reason, _, _| {
                let i = b.hook_owner().unwrap();
                let actor = &b.actors[i];
                if reason != DeathReason::Killed
                    || !b.actors[enemy].is_enemy()
                    || !actor.alive
                    || actor.hidden
                {
                    return;
                }
                let op = actor.op.clone().unwrap();
                for talent in &op.talents {
                    let Talent::HealNearbyDeath { ratio, range } = talent else {
                        continue;
                    };
                    let actor = &b.actors[i];
                    let (r, c) = actor.tile();
                    let near = if let Some(grid) = range {
                        let keys = targeting::range_keys(grid, r, c, &actor.dir, 0);
                        b.body_in_keys(enemy, &keys)
                    } else {
                        b.actors[enemy].body_tile_reach((r, c)) <= 1
                    };
                    if near {
                        let amount = b.actors[i].effective_max_hp() * ratio;
                        // Estelle's talent restores HP even while ordinary healing is blocked.
                        let options = HealOptions {
                            ignore_heal_free: true,
                            ..HealOptions::SELF
                        };
                        b.heal_with_options(i, i, amount, options);
                    }
                }
            });
    }

    pub fn knock_out(&mut self, j: usize) {
        if self.actors[j].alive {
            self.kill(j, None);
        }
    }

    /// Withdraw a living ally, preserving HP and reporting the settled exit reason.
    pub fn retreat(&mut self, unit: usize, reason: DeathReason, permanent: bool, dying: bool) {
        if !self.actors[unit].alive || self.actors[unit].is_enemy() {
            return;
        }
        let actor = &mut self.actors[unit];
        actor.fields.alive = false;
        actor.stand = f64::NEG_INFINITY;
        actor.swinging = false;
        actor.swing.clear();
        actor.attack_state_until = f64::NEG_INFINITY;
        self.set_windup(unit, None);
        self.end_departing_skill(unit);
        self.release(unit);
        if self.actors[unit].is_summon() {
            if permanent {
                self.actors[unit].removed = true;
            }
            self.retire_token(unit);
        } else if self.actors[unit].is_device() {
            let actor = &mut self.actors[unit];
            actor.removed = true;
            actor.fields.buffs.retain(|buff| buff.persist);
            actor.recalc();
            if actor.device_obstacle {
                self.grid.set_crate(actor.tile(), false);
            }
        } else {
            self.settle_operator_exit(unit, OperatorExit::Retreat { permanent, reason });
        }
        self.dispatch_death(unit, reason, None, dying);
    }

    pub fn deploy_command_reserve(&mut self, replaced: usize, reserve: usize) {
        self.retreat(replaced, DeathReason::Retreat, true, false);
        self.actors[replaced].removed = true;
        self.actors[replaced].respawn = f64::INFINITY;
        self.actors[reserve].defer_deploy = false;
        if !self.actors[reserve].alive && self.deploy(reserve, false) {
            self.add_board_piece(reserve);
        }
    }

    // Removal ends the active skill before releasing blockers or clearing buffs.
    fn end_departing_skill(&mut self, unit: usize) {
        if self.actors[unit].op.is_some() && self.actors[unit].active {
            self.actors[unit].removing = true;
            self.end_skill(unit);
            self.actors[unit].fields.active = false;
            self.actors[unit].removing = false;
        }
    }

    // Force out an operator that ended its previous field down.
    pub(super) fn force_carried_exit(&mut self, j: usize) {
        self.actors[j].hp.set(0.);
        self.actors[j].fields.alive = false;
        self.end_departing_skill(j);
        self.release(j);
        self.settle_operator_exit(j, OperatorExit::CarriedDown);
        self.dispatch_death(j, DeathReason::ForcedExit, None, false);
    }

    fn settle_operator_exit(&mut self, j: usize, reason: OperatorExit) {
        let now = self.time();
        let a = &mut self.actors[j];
        a.fields.active = false;
        a.fields.buffs.retain(|b| b.persist);
        a.recalc();
        match reason {
            OperatorExit::Killed => {
                self.deaths += 1;
                a.respawn =
                    now + a.op.as_ref().unwrap().stats.respawn_time * a.mul(Attr::RedeployMul);
            }
            OperatorExit::Retreat { permanent, .. } => {
                a.removed = permanent;
                a.respawn = if permanent {
                    f64::INFINITY
                } else {
                    now + (a.op.as_ref().unwrap().stats.respawn_time * a.mul(Attr::RedeployMul))
                        .max(0.)
                };
            }
            OperatorExit::CarriedDown => {
                if let Some(unit) = &a.op {
                    a.respawn = now + (unit.stats.respawn_time * a.mul(Attr::RedeployMul)).max(0.);
                }
            }
        }
        if a.is_waiting_operator()
            && a.seq != 0
            && a.respawn.is_finite()
            && !matches!(
                reason,
                OperatorExit::Retreat {
                    reason: DeathReason::Raid,
                    ..
                }
            )
        {
            // Preserve the fall position for effects triggered by death.
            let fallen = a.rest_tile();
            if fallen != a.home
                && self.actors.iter().enumerate().any(|(i, piece)| {
                    i != j
                        && !piece.uid.is_null()
                        && (piece.is_operator() || piece.is_summon())
                        && piece.home == fallen
                })
            {
                self.lay_at_home(j);
            }
        }
        if matches!(reason, OperatorExit::Killed) {
            self.on_ally_death(j);
        }
    }

    pub(super) fn kill(&mut self, j: usize, killer: Option<usize>) {
        if !self.actors[j].alive {
            return;
        }
        self.actors[j].hp.set(0.);
        self.on_kill_victim(killer, j);
        if !self.actors[j].alive {
            self.actors[j].hp.set(0.);
            return;
        }
        if self.actors[j].hp.get() > 0. {
            self.actors[j]
                .hp
                .set(self.actors[j].hp.get().min(self.actors[j].s.hp));
            return;
        }
        self.actors[j].hp.set(0.);
        self.actors[j].fields.alive = false;
        if self.actors[j].is_enemy() {
            self.actors[j].enemy_list_exit = Some(self.tick);
        }
        self.actors[j]
            .fields
            .content
            .insert(effect_runtime::LayerDeathTick(self.tick));
        self.end_departing_skill(j);
        self.on_knockout(j);
        self.release(j);
        if self.actors[j].enemy.is_some() {
            self.on_enemy_death(j, killer);
            if self.actors[j].in_total {
                self.killed_in_total += 1;
            }
            if self.actors[j].counted {
                self.killed += 1;
            }
            if let Some(i) = killer {
                self.on_kill(i);
                self.gain_kill_temp_layers(i, j);
                self.actors[i].kills += 1;
                if let Some(c) = &self.actors[i].op {
                    self.add_dp(i, c.profile.dp_on_kill);
                }
            }
            let bounty = &self.actors[j].spawn_input()["bounty"];
            let coins = num(bounty, "coins", 0.);
            self.coins += coins;
        } else if self.actors[j].device {
            if self.actors[j].device_obstacle {
                self.grid.set_crate(self.actors[j].tile(), false);
            }
        } else if self.actors[j].token.is_some() {
            self.retire_token(j);
        } else {
            self.settle_operator_exit(j, OperatorExit::Killed);
        }
        // The ursus kill hook has no faction or kind filter (「击倒其他单位」).
        if self.actors[j].enemy.is_none()
            && let Some(i) = killer
        {
            self.gain_kill_temp_layers(i, j);
        }
        self.dispatch_death(j, DeathReason::Killed, killer, false);
    }
    pub(super) fn revive_after_death(&mut self, j: usize, reason: DeathReason, early: bool) {
        if reason != DeathReason::Killed || !self.actors[j].is_operator() {
            return;
        }
        let slot = self.field_slot(j);
        let local = j - self.field.players[slot].roster_start;
        for h in 0..self.field_effects(slot).hooks::<ReviveOnExit>().len() {
            let hook = &self.field_effects(slot).hooks::<ReviveOnExit>()[h];
            if (hook.priority() > 11) != early {
                continue;
            }
            let sp = hook.sp_on_exit(local, reason);
            if sp > 0. {
                // The bond remembers the operators present when it was installed. The fallen one gets nothing,
                // even when an earlier revive has already stood it up again.
                let (_, roster) = self.player_effect_roster(slot);
                for i in roster {
                    let actor = &self.actors[i];
                    if i != j && actor.is_operator() && actor.alive {
                        self.gain_skill_points(i, sp, SpSource::Bond, SpGainOptions::default());
                    }
                }
            }
            // An earlier revive already answered this knock-out when the operator stands again or holds a card.
            let actor = &self.actors[j];
            let (answered, removed) = (actor.alive || actor.has_reborn_card(), actor.removed);
            let mut rng = self.rng;
            let effects = self.field_effects_mut(slot);
            let hook = &mut effects.state.get_or_default::<Vec<ReviveOnExit>>()[h];
            let revived = hook.on_exit(local, reason, answered, removed, &effects.layers, &mut rng);
            self.rng = rng;
            if revived {
                self.grant_reborn_card(j);
            }
        }
    }

    /// Hand a waiting operator a revive card: its redeploy time drops to now and its next deployment is free.
    /// The seat's 0.2 s deployment poll brings it back, at most one piece per poll, once its tile is free.
    pub fn grant_reborn_card(&mut self, j: usize) {
        let now = self.time();
        let a = &mut self.actors[j];
        if !a.is_waiting_operator() {
            return;
        }
        a.respawn = a.respawn.min(now);
        a.fields.content.get_or_default::<RebornCard>().pending = true;
    }
}
