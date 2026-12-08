use super::super::*;
use super::helpers::DamageOrigin;

impl Battle {
    pub fn lose_hp_credited(
        &mut self,
        target: usize,
        amount: f64,
        kind: DamageType,
        source: Option<usize>,
        credit: Option<usize>,
        tags: &[&'static str],
    ) -> f64 {
        if !self.actors[target].alive || !amount.is_finite() || amount <= 0. {
            return 0.;
        }
        let mut event = DamageEvent::new(source, kind, amount);
        let loss = match kind {
            DamageType::Phys | DamageType::Arts => {
                let (phys, arts) = self.mitigated_phys_arts(target, None, &event, amount, true);
                if kind == DamageType::Phys { phys } else { arts }
            }
            DamageType::True => amount,
            _ => return 0.,
        };
        if !loss.is_finite()
            || loss <= 0.
            || (!tags.contains(&"noHitLimit") && self.boss_hit_cancelled(target, loss))
        {
            return 0.;
        }
        event.credit = credit;
        event.attack_type = AttackType::None;
        event.no_sp = true;
        event.tags.push("hpLoss");
        for tag in tags {
            if !event.tags.contains(tag) {
                event.tags.push(tag);
            }
        }
        self.apply_hp_decrease(None, target, &event, loss)
    }

    pub(super) fn apply_hp_decrease(
        &mut self,
        origin: Option<DamageOrigin>,
        j: usize,
        event: &DamageEvent,
        damage: f64,
    ) -> f64 {
        let t = &self.actors[j];
        let before = t.hp.get();
        let kind = event.kind;
        let counted = origin.is_some()
            && damage > 0.0
            && (t.flag(Flag::HitCount) || t.flag(Flag::HitCountArts));
        let hp_damage = if counted {
            if t.flag(Flag::HitCount) || matches!(kind, DamageType::Arts | DamageType::True) {
                1.0
            } else {
                0.0
            }
        } else {
            damage
        };
        // A hit-count guard that cancels counted hits (or rejects non-matching damage types,
        // such as arts/true-only counters) leaves the attacker with zero applied damage so
        // downstream on-damage callbacks do not fire.
        let rejected = counted && hp_damage == 0.;
        let cancelled = (counted && (t.flag(Flag::HitCancel) || rejected)).then(|| {
            let mut event = event.clone();
            if !event.tags.contains(&CANCELLED) {
                event.tags.push(CANCELLED);
            }
            event
        });
        let dealt = if let Some(dealt) = self.apply_boss_hp_decrease(j, hp_damage, event.credit) {
            dealt
        } else {
            let floor = if self.actors[j].flag(Flag::Undeadable) {
                before.min(1.)
            } else {
                0.
            };
            self.actors[j].hp.set((before - hp_damage).max(floor));
            if self.actors[j].hp.get() <= 0.0 {
                let mut prevented = false;
                self.on_fatal(j, event, damage, &mut prevented);
                if prevented && self.actors[j].alive && self.actors[j].hp.get() < 1. {
                    self.actors[j].hp.set(self.actors[j].s.hp.min(1.));
                }
            }
            (before - self.actors[j].hp.get()).max(0.)
        };
        self.actors[j].taken += dealt;
        self.actors[j].last_hit_at = self.time();
        let credit = event.credit;
        if let Some(i) =
            credit.filter(|&i| self.actors[i].enemy.is_some() != self.actors[j].enemy.is_some())
        {
            self.actors[i].dealt += dealt;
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

        let (event, damage) = match &cancelled {
            Some(event) => (event, 0.),
            None => (event, damage),
        };
        // Modifier and damageApplied describe HP damage, not HP loss.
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
        if let Some(origin) = origin {
            self.after_injury(origin, j, damage);
        } else {
            self.defensive_status(event.source, event.credit, j, damage, true);
        }
        if let Some(c) = self.actors[j].op.clone() {
            if let Some(k) = &c.skill {
                let now = self.time();
                let t = &mut self.actors[j];
                let timed = matches!(
                    k.kind,
                    SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                );
                if !event.no_sp
                    && origin != Some(DamageOrigin::Deepsea)
                    && k.sp_type == SpType::Hurt
                    && !(t.active && timed)
                {
                    self.gain_skill_points(j, 1., SpSource::Hurt, SpGainOptions::default());
                }
                let t = &self.actors[j];
                let official = t.skill_trigger(k).0 == SkillTrigger::Official
                    && k.trigger_conditions
                        .contains(&TriggerCondition::OnTakeDamage);
                if t.alive
                    && (!event.no_sp
                        && t.skill_trigger(k).0 == SkillTrigger::TakeDamage
                        && t.ready(k, now, false)
                        || official && origin.is_some() && t.ready(k, f64::INFINITY, false))
                {
                    let block = t.op_ready;
                    if self.activate(j, k) && official {
                        self.actors[j].op_ready = block;
                    }
                }
            }
        }
        if self.boss_target_hp(j).unwrap_or(self.actors[j].hp.get()) <= 0.0 && self.actors[j].alive
        {
            self.kill(j, credit);
        }
        if origin.is_some()
            && damage > 0.
            && let Some(callback) = &event.on_applied
        {
            (callback.0)(self, j, event);
        }
        dealt
    }

    pub(super) fn hit_taken(&mut self, j: usize, _event: &DamageEvent) {
        let Some(c) = self.actors[j].op.clone() else {
            return;
        };
        let Some(k) = &c.skill else { return };
        let t = &self.actors[j];
        if t.alive
            && t.skill_trigger(k).0 == SkillTrigger::Official
            && k.trigger_conditions
                .contains(&TriggerCondition::OnTakeDamage)
            && t.ready(k, f64::INFINITY, false)
        {
            let block = t.op_ready;
            if self.activate(j, k) {
                self.actors[j].op_ready = block;
            }
        }
    }

    /// Final fields cancel the whole hit using the post-calculation, pre-injury estimate.
    pub(super) fn boss_hit_cancelled(&self, target: usize, amount: f64) -> bool {
        self.final_phase.is_some() && self.actors[target].is_boss() && amount.ceil() >= 300_000.
    }

    /// Post-injury HP settlement. A pool-backed target bypasses the ordinary fatal hook.
    fn apply_boss_hp_decrease(
        &mut self,
        target: usize,
        hp_damage: f64,
        credit: Option<usize>,
    ) -> Option<f64> {
        if !self.actors[target].is_boss() {
            return None;
        }
        let phase = self.final_phase.as_mut()?;
        let pool = phase.pool.as_mut()?;
        let before = pool.hp();
        let dealt = pool.damage(hp_damage);
        pool.sync_actor(&mut self.actors[target]);
        if let Some(i) = credit.filter(|&i| !self.actors[i].is_enemy()) {
            if self.field.players.len() > 1 {
                if let Some(slot) = self.actors[i].field_owner {
                    let settlement = &mut self.field.players[slot].settlement;
                    settlement.boss_damage += dealt;
                }
            } else if !self.actors[i].device {
                phase.credited_damage += dealt;
            }
        }
        if self.match_events.is_some() && before > 0. && hp_damage.is_finite() && hp_damage > 0. {
            let credit = credit
                .filter(|&i| !self.actors[i].is_enemy())
                .map(|i| self.match_credit(i, 0));
            self.match_events
                .as_mut()
                .unwrap()
                .push(json!(["hit", hp_damage, credit]));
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

    pub fn has_hp(&self, target: usize) -> bool {
        let actor = &self.actors[target];
        actor.alive && self.boss_target_hp(target).unwrap_or(actor.hp.get()) > 0.
    }
}
