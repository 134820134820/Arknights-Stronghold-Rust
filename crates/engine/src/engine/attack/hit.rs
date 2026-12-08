use super::super::*;
use super::effects::{InjuryCleanup, injury};
use super::helpers::DamageOrigin;

impl Battle {
    pub(in crate::engine) fn attack_damage_with_skill(
        &mut self,
        source: usize,
        target: usize,
        kind: DamageType,
        amount: f64,
        path: AttackPath,
        is_skill: bool,
        source_attack: Option<u32>,
    ) -> f64 {
        let a = &self.actors[source];
        let melee = a
            .enemy_ability()
            .is_some_and(|ability| (self.registry.waves.attack_profile)(a, ability).melee_damage);
        let path = if melee { AttackPath::Melee } else { path };
        let mut event = DamageEvent::new(Some(source), kind, amount);
        event.path = Some(path);
        event.is_attack = true;
        event.is_skill = is_skill;
        event.source_attack = source_attack;
        self.resolve_event(DamageOrigin::Direct(source, path), target, event)
    }

    /// Apply content-authored HP damage using the same hooks and injury pipeline as attacks.
    pub fn deal_damage(&mut self, target: usize, event: DamageEvent) -> f64 {
        let origin = match (event.source, event.is_attack, event.credit) {
            (Some(i), true, _) => DamageOrigin::Direct(i, event.path.unwrap_or(AttackPath::Melee)),
            (Some(i), false, _) if event.attack_type == AttackType::Addition => {
                DamageOrigin::Additional(i)
            }
            (Some(i), false, _) => DamageOrigin::Skill(i),
            (None, _, Some(i)) => DamageOrigin::Environmental(i),
            (None, _, None) => DamageOrigin::Terrain,
        };
        self.resolve_event(origin, target, event)
    }

    pub(super) fn resolve_event(
        &mut self,
        origin: DamageOrigin,
        j: usize,
        mut event: DamageEvent,
    ) -> f64 {
        if event.kind == DamageType::Element {
            self.apply_gauge(j, event);
            return 0.;
        }
        if !self.actors[j].alive || self.actors[j].hidden {
            return 0.;
        }
        if self.actors[j].flag(Flag::Invulnerable) {
            self.hit_taken(j, &event);
            return 0.;
        }
        if self.sleep_blocks(j, &event) || self.liftoff_evades(j, &event) {
            return 0.;
        }
        let source = event.source;
        if let DamageOrigin::Direct(i, _) = origin {
            self.on_attack_scale(i, &mut event.amount);
        }
        self.on_damage_hit(j, &mut event);
        if event.cancel || !self.actors[j].alive {
            return 0.;
        }
        if self.actors[j].flag(Flag::Invulnerable) {
            self.hit_taken(j, &event);
            return 0.;
        }
        if self.sleep_blocks(j, &event) {
            return 0.;
        }
        if event.kind == DamageType::Element {
            self.apply_gauge(j, event);
            return 0.;
        }
        if source.is_some() && event.calculation == Calculation::Base {
            self.on_damage_calculate(j, &mut event);
        }
        if event.cancel || !self.actors[j].alive {
            return 0.;
        }
        if self.actors[j].flag(Flag::Invulnerable) {
            self.hit_taken(j, &event);
            return 0.;
        }
        if self.sleep_blocks(j, &event) {
            return 0.;
        }
        if event.kind == DamageType::Element {
            self.apply_gauge(j, event);
            return 0.;
        }
        let kind = event.kind;
        let mut amount = event.amount;
        let mut outgoing = event.multiplier;
        let a = source.map(|i| &self.actors[i]);
        let t = &self.actors[j];
        if t.enemy.is_some() && t.flag(Flag::BurstLock) {
            if let Some(unit) = a.and_then(|actor| actor.op.as_ref()) {
                for talent in &unit.talents {
                    if let Talent::BurstDamageScale { scale } = talent {
                        amount *= scale;
                    }
                }
            }
        }
        if event.calculation != Calculation::Resolved
            && t.enemy.is_some()
            && matches!(
                origin,
                DamageOrigin::Direct(..) | DamageOrigin::Skill(_) | DamageOrigin::Additional(_)
            )
            && let Some((a, c)) = a.and_then(|a| a.op.as_ref().map(|c| (a, c)))
        {
            let best = self.actors[..self.n_ops]
                .iter()
                .filter(|a| a.alive)
                .flat_map(|a| &a.op.as_ref().unwrap().talents)
                .filter_map(|talent| match talent {
                    Talent::NationAttackScale { scale } => Some(*scale),
                    _ => None,
                })
                .fold(0., f64::max);
            amount *= Talent::nation_attack_multiplier(
                best,
                &c.nation,
                t.hp.get() / t.s.hp,
                a.hp.get() / a.s.hp,
            );
        }
        let (physical, arts) = self.mitigated_phys_arts(j, source, &event, amount, true);
        let mut damage = match kind {
            DamageType::Phys => physical,
            DamageType::Arts => arts,
            DamageType::True => amount,
            DamageType::Elemental => {
                amount
                    * (1.
                        - t.enemy
                            .as_ref()
                            .map_or(0., |e| e.ep_damage_resistance)
                            .clamp(0., 100.)
                            / 100.)
                        .max(0.05)
            }
            DamageType::Element | DamageType::Heal | DamageType::None => {
                self.actors[j]
                    .fault
                    .get_or_insert_with(|| format!("damage type {}", kind.key()));
                return 0.;
            }
        };
        if event.calculation == Calculation::Resolved {
            damage = amount;
        } else if let Some(a) = a {
            outgoing *= a.mul(Attr::DmgDealtMul)
                * match kind {
                    DamageType::Arts => a.mul(Attr::ArtsDealtMul),
                    DamageType::Phys => a.mul(Attr::PhysDealtMul),
                    _ => 1.,
                };
        }
        damage *= outgoing;
        if !damage.is_finite() || damage < 0. {
            damage = 0.;
        }
        self.on_damage_output(j, &mut event, &mut damage);
        if event.cancel || !self.actors[j].alive {
            return 0.;
        }
        damage = if damage.is_finite() {
            damage.max(0.)
        } else {
            0.
        };
        if source.is_some() {
            self.on_damage_before_apply(j, &mut event, &mut damage);
            if event.cancel || !self.actors[j].alive {
                return 0.;
            }
            damage = if damage.is_finite() {
                damage.max(0.)
            } else {
                0.
            };
        }
        if self.actors[j].is_boss() {
            let t = &self.actors[j];
            let multiplier = match kind {
                DamageType::Phys => t.mul(Attr::DmgTakenMul) * t.mul(Attr::PhysTakenMul),
                DamageType::Arts => t.mul(Attr::DmgTakenMul) * t.mul(Attr::ArtsTakenMul),
                DamageType::Elemental => t.mul(Attr::ElementalTakenMul),
                _ => t.mul(Attr::DmgTakenMul) * t.mul(Attr::TrueTakenMul),
            };
            let estimate = damage * multiplier;
            if estimate.is_finite() && self.boss_hit_cancelled(j, estimate) {
                return 0.;
            }
        }
        let (stopped, cancelled, after) = injury(
            self,
            j,
            &mut damage,
            kind,
            &event,
            event.can_dodge && origin != DamageOrigin::EnemyBleed,
        );
        if stopped {
            self.hit_taken(j, &event); // dodged / blocked (a full shield notifies through HP)
        }
        let hit_counted = damage > 0.0
            && (self.actors[j].flag(Flag::HitCount) || self.actors[j].flag(Flag::HitCountArts));
        let hit_rejected = hit_counted
            && !self.actors[j].flag(Flag::HitCount)
            && !matches!(kind, DamageType::Arts | DamageType::True);
        let hit_cancelled = hit_counted && (self.actors[j].flag(Flag::HitCancel) || hit_rejected);
        if (cancelled || hit_cancelled) && !stopped && !event.tags.contains(&CANCELLED) {
            event.tags.push(CANCELLED);
        }
        if !stopped && !hit_cancelled && source.is_some() {
            self.on_damage_landing(j, &event, damage);
        }
        let removed = if stopped {
            0.
        } else {
            self.settle_injury(origin, j, &event, damage)
        };
        for settled in after {
            match settled {
                InjuryCleanup::Callback(run) => run(self, j, &event),
                InjuryCleanup::RemoveBuff(seq) => self.actors[j].remove_by_seq(seq),
            }
        }
        removed
    }
}
