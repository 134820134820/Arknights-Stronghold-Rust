use super::*;

enum OperatorExit {
    Killed,
    CarriedDown,
    Retreat {
        permanent: bool,
        reason: DeathReason,
    },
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
                mods: old.mods.clone(),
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
            // kept even when it ends first: the holder may be withdrawn before (review astra-6 [P2])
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
                // the holder's own source refreshes it; another source never lends it its end (review astra-7 [1])
                old.left = duration;
            }
        }
    }
    /// Take back every grant `source` holds in the strongest-wins effect `key` on `j` (an aura whose condition no longer
    /// holds, e.g. weak[aura] FinishDerivedBuff): its waiting entries go, and if it holds the effect now, the strongest
    /// remaining grant takes over with its own time left, or the effect ends.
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
        // a dead unit takes no new holder (JS withdrawStrongest: target.alive; 凛御银灰 S3 fragile on a fallen enemy)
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
    pub(super) fn resist_ticker() -> BuffTicker {
        BuffTicker {
            interval: 5.,
            acc: 0.,
            data: 0.,
            tick: Self::decay_resisted_palsy,
        }
    }

    fn decay_resisted_palsy(&mut self, j: usize, _: &Buff) {
        let target = &mut self.actors[j];
        if let Some(palsy) = target.fields.buffs.iter_mut().find(|b| b.key == "palsy") {
            if palsy.stacks <= 1 {
                target.remove("palsy");
            } else {
                palsy.stacks -= 1;
                target.recalc();
            }
        }
    }

    /// 抵抗 of a unit: the share of a resistible status's time it removes. Several never compound: the client's
    /// status_resistance[inf] / [limit] share the override key status_resistance[bonus] (DEFAULT: only the strongest
    /// is enabled), so the strongest value wins.
    pub fn resistance(&self, unit: usize) -> f64 {
        self.actors[unit]
            .buffs
            .iter()
            .filter_map(|b| {
                b.mods["statusResistance"].as_f64().or_else(|| {
                    (b.catalogue_status && b.key == "resist")
                        .then(|| b.value.filter(|value| value.is_finite()).unwrap_or(0.5))
                })
            })
            .fold(0., f64::max)
    }

    /// Buff._PreprocessDeltaTime: a resistible status on `unit` advances by Δt / this each frame, i.e. it lasts
    /// duration × (1 − 抵抗); floor 0.001 (the client: max(0.001, oneMinusStatusResistance × (1 − 异常抗性))).
    pub fn resist_scale(&self, unit: usize) -> f64 {
        (1. - self.resistance(unit)).max(0.001)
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
        // 抵抗 no longer shortens the status here: its time runs faster while it is held (engine buff tick).
        let resistible = !event.resist_applied && status.is_status_resistible();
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
                    0.2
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
                    if status == Status::Resist && buff.ticker.is_none() {
                        buff.ticker = Some(Self::resist_ticker());
                    }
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
        if matches!(status, Status::Levitate | Status::Groundbind) && self.actors[j].mass() > 3. {
            event.duration *= 0.5;
        }
        let duration = event.duration;
        if status == Status::Cold && !freeze_immune {
            let prev = self.actors[j]
                .buffs
                .iter()
                .find(|v| v.key == "cold")
                .map(|v| v.left);
            if let Some(prev) = prev {
                // Both spans are valid here: the longer one freezes.
                // both spans unscaled; the 冻结 is resistible itself (buff c2e_freeze[double_cold]: YES)
                let froze = self.status_inner(
                    source,
                    j,
                    StatusEvent::new(Status::Freeze, prev.max(duration)),
                );
                if !self.actors[j].alive {
                    return false;
                }
                if froze && enemy {
                    self.actors[j].remove("cold");
                    return true;
                }
            }
        }
        let (mut buff, existing) = match self.actors[j].buffs.iter().find(|b| b.key == key) {
            Some(b) => (b.clone(), true),
            None => (Buff::new(key, Value::Null), false),
        };
        buff.left = if existing {
            duration.max(buff.left)
        } else {
            duration
        };
        buff.mods = m;
        buff.flags = f;
        buff.catalogue_status = true;
        if !existing {
            buff.source = source;
            buff.value = event.value;
            buff.resistible = resistible;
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
                Some(token) if token.owner != unit => unit = token.owner,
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
        if !self.actors[reserve].alive {
            self.deploy(reserve, false);
        }
    }

    // JS _remove ends the active skill before releasing blockers or clearing its buffs.
    fn end_departing_skill(&mut self, unit: usize) {
        if self.actors[unit].op.is_some() && self.actors[unit].active {
            self.actors[unit].removing = true;
            self.end_skill(unit);
            self.actors[unit].fields.active = false;
            self.actors[unit].removing = false;
        }
    }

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
            let bounty = &self.actors[j].input["bounty"];
            self.coins += num(bounty, "coins", 0.);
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
        let now = self.time();
        let slot = self.field_slot(j);
        let local = j - self.field.players[slot].roster_start;
        for h in 0..self.field_effects(slot).hooks::<ReviveOnExit>().len() {
            let hook = &self.field_effects(slot).hooks::<ReviveOnExit>()[h];
            if (hook.priority() > 11) != early {
                continue;
            }
            let sp = hook.sp_on_exit(local, reason);
            if sp > 0. {
                // The bond remembers the operators present when it was installed.
                let (_, roster) = self.player_effect_roster(slot);
                for i in roster {
                    let actor = &self.actors[i];
                    if actor.is_operator() && actor.alive {
                        self.gain_skill_points(i, sp, SpSource::Bond, SpGainOptions::default());
                    }
                }
            }
            let (alive, removed) = (self.actors[j].alive, self.actors[j].removed);
            let mut rng = self.rng;
            let effects = self.field_effects_mut(slot);
            let revived = effects.state.get_or_default::<Vec<ReviveOnExit>>()[h].on_exit(
                local,
                reason,
                alive,
                removed,
                now,
                &effects.layers,
                &mut rng,
            );
            self.rng = rng;
            if revived && self.redeploy_operator(j, None, false) {
                self.field_effects_mut(slot).hooks_mut::<ReviveOnExit>()[h].record_deploy();
            }
        }
    }
}
