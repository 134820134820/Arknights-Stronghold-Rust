use super::super::*;
use super::helpers::DamageOrigin;
use crate::engine::hooks::Fatal;

impl Battle {
    /// A direct HP loss: it keeps its own type and skips the hit pipeline.
    pub fn lose_hp_credited(
        &mut self,
        target: usize,
        amount: f64,
        kind: DamageType,
        source: Option<usize>,
        credit: Option<usize>,
        tags: &[&'static str],
    ) -> f64 {
        if !self.has_hp(target) || !amount.is_finite() || amount <= 0. {
            return 0.;
        }
        let mut event = DamageEvent::classified(source, kind, amount, DamagePath::NotApplicable, AttackType::None);
        let loss = match kind {
            DamageType::Phys => event.physical_damage(None, &self.actors[target], amount),
            DamageType::Arts => event.arts_damage(None, &self.actors[target], amount, true),
            DamageType::True => amount,
            _ => return 0.,
        };
        if !loss.is_finite()
            || loss <= 0.
            || (!tags.contains(&"noHitLimit") && self.boss_hit_cancelled(target, loss))
        {
            return 0.;
        }
        event.attribute_to(credit);
        event.no_sp = true;
        event.tags.push("hpLoss");
        for tag in tags {
            if !event.tags.contains(tag) {
                event.tags.push(tag);
            }
        }
        self.apply_hp_decrease(None, target, &mut event, loss)
    }

    pub(super) fn apply_hp_decrease(
        &mut self,
        origin: Option<DamageOrigin>,
        j: usize,
        event: &mut DamageEvent,
        damage: f64,
    ) -> f64 {
        let t = &self.actors[j];
        let counter = origin.and_then(|_| self.counter_damage(j, event.kind, damage));
        let hp_damage = counter.unwrap_or(damage);
        let counted = counter.is_some();
        // A hit counter may cancel the hit and deal its own fixed damage. The attacker's hit then
        // counts as cancelled: nothing that follows applied damage runs, but the count itself is unchanged. A
        // counter that takes only some damage types (青瓷茶器: arts or true only) rejects any other hit, which is
        // treated as cancelled in the same way.
        let rejected = counted && hp_damage == 0.;
        let cancelled = counted && (t.flag(Flag::HitCancel) || rejected);
        let dealt = self.deduct_hp(j, event, hp_damage, damage);
        self.actors[j].last_hit_at = self.time();
        let damage = if cancelled {
            if !event.tags.contains(&CANCELLED) {
                event.tags.push(CANCELLED);
            }
            0.
        } else {
            damage
        };
        // Reported only for damage to HP.
        if origin.is_some() && damage > 0. {
            self.on_modifier_applied(
                event.source,
                event.credit,
                j,
                damage,
                &hooks::AppliedModifier::Damage {
                    damage: event,
                    hp_removed: dealt,
                },
            );
            self.on_damage_applied(j, event, damage, dealt);
        }
        self.on_damage_taken(j, event, damage);
        self.finish_hp_decrease(j, event.killer);
        if origin.is_some()
            && damage > 0.
            && let Some(callback) = &event.on_applied
        {
            (callback.0)(self, j, event);
        }
        dealt
    }

    /// Pure HP loss that does not notify damage-taken listeners. Ordinary lose_hp does.
    pub fn apply_skipped_loss(
        &mut self,
        target: usize,
        amount: f64,
        source: Option<usize>,
        tags: &[&'static str],
    ) -> f64 {
        let mut event = DamageEvent::classified(
            source, DamageType::True, amount,
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        event.no_sp = true;
        event.tags.push("hpLoss");
        event.tags.extend_from_slice(tags);
        self.apply_skipped_damage(target, &event)
    }

    /// HP cost that cannot kill the unit and does not notify damage-taken listeners.
    pub fn pay_nonlethal_hp_cost(&mut self, target: usize, amount: f64) -> f64 {
        let mut event = DamageEvent::classified(
            Some(target), DamageType::True, amount,
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        event.no_sp = true;
        event.nonlethal = true;
        self.apply_skipped_damage(target, &event)
    }

    /// Applies damage the caller has already calculated, without a hit: no injury effects, SP, transfers or
    /// on-damage events. HP safeguards and kill credit still apply.
    pub fn apply_skipped_damage(&mut self, j: usize, event: &DamageEvent) -> f64 {
        let target = &self.actors[j];
        let damage = event.amount;
        if !self.has_hp(j)
            || !damage.is_finite()
            || damage <= 0.
            || self.boss_hit_cancelled(j, damage)
        {
            return 0.;
        }
        // Such a unit cancels skipped damage from others.
        if target.flag(Flag::HitCancel) && event.source != Some(j) {
            return 0.;
        }
        if let Some(filter) = target.content().get::<SkippedDamageFilter>()
            && !(filter.0)(self, j, event)
        {
            return 0.;
        }
        // Units whose HP is a number of hits still count this damage.
        let hp_damage = self.counter_damage(j, event.kind, damage).unwrap_or(damage);
        if hp_damage == 0. {
            return 0.;
        }
        let dealt = self.deduct_hp(j, event, hp_damage, damage);
        self.finish_hp_decrease(j, event.killer);
        dealt
    }

    fn counter_damage(&self, j: usize, kind: DamageType, damage: f64) -> Option<f64> {
        let t = &self.actors[j];
        if damage <= 0. {
            None
        } else if t.flag(Flag::HitCount) {
            Some(1.)
        } else if t.flag(Flag::HitCountArts) {
            Some(if matches!(kind, DamageType::Arts | DamageType::True) {
                1.
            } else {
                0.
            })
        } else {
            None
        }
    }

    fn deduct_hp(&mut self, j: usize, event: &DamageEvent, hp_damage: f64, damage: f64) -> f64 {
        let before = self.actors[j].hp.get();
        let dealt = if let Some(dealt) = self.apply_boss_hp_decrease(j, hp_damage, event) {
            dealt
        } else {
            let floor = if event.nonlethal { before.min(1.) } else { 0. };
            let mut delta = if event.nonlethal { -hp_damage.min(before - floor) } else { -hp_damage };
            self.on_hp_delta(j, &mut delta);
            self.actors[j].put_hp((before + delta).max(floor));
            let mut outcome = if self.actors[j].flag(Flag::Undeadable) {
                Fatal::Held
            } else {
                Fatal::Lethal
            };
            if self.actors[j].hp.get() <= 0.0 {
                self.on_fatal(j, event, damage, &mut outcome);
            }
            if !outcome.is_lethal() && self.actors[j].alive && self.actors[j].hp.get() < 1. {
                self.actors[j].put_hp(self.actors[j].s.hp.min(1.));
            }
            (before - self.actors[j].hp.get()).max(0.)
        };
        self.actors[j].taken += dealt;
        if dealt > 0. {
            self.on_hp_removed(j, dealt);
        }
        let killer = event.killer;
        if let Some(i) =
            killer.filter(|&i| self.actors[i].enemy.is_some() != self.actors[j].enemy.is_some())
        {
            self.actors[i].dealt += dealt;
            // Both damage and direct HP loss count toward the owner's results.
            if self.field.players.len() > 1
                && !self.actors[i].is_enemy()
                && let Some(slot) = self.actors[i].field_owner
            {
                self.field.players[slot].settlement.damage += dealt;
            }
            if self.actors[i].op.is_some() || self.actors[i].token.is_some() {
                self.damage += dealt;
            }
        }

        dealt
    }

    fn finish_hp_decrease(&mut self, j: usize, killer: Option<usize>) {
        if self.boss_target_hp(j).unwrap_or(self.actors[j].hp.get()) <= 0.0 && self.actors[j].alive
        {
            self.kill(j, killer);
        }
    }

    /// A hit reaction can start an idle skill even if dodge, block or damage immunity prevents the HP loss.
    /// The periodic casting delay stays unchanged. Earlier immunity checks pass no event. On a dodge the
    /// on-hit skill trigger still runs, after SP is handled.
    pub(super) fn hit_taken(&mut self, j: usize, event: Option<&DamageEvent>) {
        let Some(c) = &self.actors[j].op else {
            return;
        };
        let Some(k) = &c.skill else { return };
        let t = &self.actors[j];
        if !t.alive {
            return;
        }
        let rule = t.skill_trigger(k).0;
        if rule == SkillTrigger::TakeDamage
            && event.is_some_and(|hit| !hit.no_sp)
            && t.ready(k, self.time())
        {
            let c = Rc::clone(c);
            self.activate(j, c.skill.as_ref().unwrap());
        } else if rule == SkillTrigger::Official
            && k.trigger_conditions
                .contains(&TriggerCondition::OnTakeDamage)
            && t.ready(k, f64::INFINITY)
        {
            let c = Rc::clone(c);
            let k = c.skill.as_ref().unwrap();
            if self.cast_trigger_allows(j, k) {
                let block = self.actors[j].op_ready;
                if self.activate(j, k) {
                    self.actors[j].op_ready = block;
                }
            }
        }
    }

    // Each hit on the boss is rounded up to a whole number before the limit check and accumulation.
    fn boss_hit_amount(amount: f64) -> f64 {
        f64::from((amount as f32).ceil())
    }

    /// Final fields cancel a hit that would still take this much.
    pub(super) fn boss_hit_cancelled(&self, target: usize, amount: f64) -> bool {
        self.final_phase.is_some()
            && self.actors[target].is_boss()
            && Self::boss_hit_amount(amount) >= 300_000.
    }

    /// Post-injury HP settlement. A pool-backed target bypasses the ordinary fatal hook.
    fn apply_boss_hp_decrease(
        &mut self,
        target: usize,
        hp_damage: f64,
        event: &DamageEvent,
    ) -> Option<f64> {
        if !self.actors[target].is_boss() {
            return None;
        }
        let pool = self.final_phase.as_mut()?.pool.as_mut()?;
        let attacker = event.killer.filter(|&i| !self.actors[i].is_enemy());
        let seat = self.field.boss_owner(attacker.map(|i| &self.actors[i]), self.actors[target].tile());
        let before = pool.hp();
        let hp_damage = pool.share(Self::boss_hit_amount(hp_damage), self.actors[target].s.hp);
        let dealt = pool.damage(hp_damage);
        pool.sync_actor(&mut self.actors[target]);
        if let Some(slot) = seat {
            self.field.players[slot].settlement.boss_damage += dealt;
        }
        if self.match_events.is_some() && before > 0. && hp_damage.is_finite() && hp_damage > 0. {
            let credit = self.match_credit(attacker, seat, 0);
            if let Some(events) = self.match_events.as_mut() {
                events.push(json!(["hit", hp_damage, credit]));
            }
        }
        Some(dealt)
    }

    /// A leader's death after damage riders depends on the pool, even if its HP was changed by a hook.
    pub(super) fn boss_target_hp(&self, target: usize) -> Option<f64> {
        if self.actors[target].is_boss() {
            self.boss_pool().map(BossPool::hp)
        } else {
            None
        }
    }

    /// The alive flag can still be set during a lethal hit's damage event, so HP is checked too.
    pub fn has_hp(&self, target: usize) -> bool {
        let actor = &self.actors[target];
        actor.alive && self.boss_target_hp(target).unwrap_or(actor.hp.get()) > 0.
    }
}
