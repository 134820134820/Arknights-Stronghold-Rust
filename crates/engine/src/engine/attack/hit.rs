use super::super::*;
use super::effects::{InjuryCleanup, injury};
use super::helpers::DamageOrigin;

/// The talent is a global aura over its owner's own units.
/// Talents are fixed for the battle, but a provider may fall, redeploy or join from the bench between hits.
#[derive(Debug, Default)]
struct NationBonuses {
    providers: Vec<(usize, f64)>,
    scanned: usize,
}

impl NationBonuses {
    fn strongest(&mut self, actors: &[Actor], seat: Option<usize>) -> f64 {
        for (i, a) in actors.iter().enumerate().skip(self.scanned) {
            for talent in a.op.iter().flat_map(|op| &op.talents) {
                if let Talent::NationAttackScale { scale } = talent {
                    self.providers.push((i, *scale));
                }
            }
        }
        self.scanned = actors.len();
        self.providers
            .iter()
            .filter(|&&(i, _)| actors[i].alive && actors[i].field_owner == seat)
            .fold(0., |best, &(_, scale)| best.max(scale))
    }
}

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
        let melee = self.actors[source].enemy_attack_profile().melee_damage;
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
        // Dodged or blocked hits still count as incoming
        // hits for skills triggered by being attacked.
        if self.actors[j].flag(Flag::Invulnerable) {
            self.hit_taken(j, None);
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
            self.hit_taken(j, None);
            return 0.;
        }
        if self.sleep_blocks(j, &event) {
            return 0.;
        }
        if event.kind == DamageType::Element {
            self.apply_gauge(j, event);
            return 0.;
        }
        if source.is_some()
            && event.calculation == Calculation::Base
            && !self.hooks.on_damage_calculate.is_empty()
        {
            self.on_damage_calculate(j, &mut event);
            if event.cancel || !self.actors[j].alive {
                return 0.;
            }
            if self.actors[j].flag(Flag::Invulnerable) {
                self.hit_taken(j, None);
                return 0.;
            }
            if self.sleep_blocks(j, &event) {
                return 0.;
            }
            if event.kind == DamageType::Element {
                self.apply_gauge(j, event);
                return 0.;
            }
        }
        let kind = event.kind;
        let mut outgoing = event.multiplier;
        let a = source.map(|i| &self.actors[i]);
        let t = &self.actors[j];
        if t.enemy.is_some() && t.flag(Flag::BurstLock) {
            if let Some(unit) = a.and_then(|actor| actor.op.as_ref()) {
                for talent in &unit.talents {
                    if let Talent::BurstDamageScale { scale } = talent {
                        event.amount *= scale;
                    }
                }
            }
        }
        // Apply the faction attack bonus before the
        // target's defence or resistance reduces the damage.
        // `event.amount` is then the hit's final attack.
        if event.calculation != Calculation::Resolved
            && t.enemy.is_some()
            && matches!(
                origin,
                DamageOrigin::Direct(..) | DamageOrigin::Skill(_) | DamageOrigin::Additional(_)
            )
            && let Some((a, c)) = a.and_then(|a| a.op.as_ref().map(|c| (a, c)))
        {
            let best = self
                .content
                .get_or_default::<NationBonuses>()
                .strongest(&self.actors, a.field_owner);
            event.amount *= Talent::nation_attack_multiplier(
                best,
                &c.nation,
                t.hp.get() / t.s.hp,
                a.hp.get() / a.s.hp,
            );
        }
        let amount = event.amount;
        let mut damage = match kind {
            DamageType::Phys => event.physical_damage(a, t, amount),
            DamageType::Arts => event.arts_damage(a, t, amount, true),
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
        if source.is_some() && !self.hooks.on_damage_before_apply.is_empty() {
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
        // SP for being hit is gained before the target's buffs can dodge or block.
        // Hits rejected earlier and direct HP loss never get here.
        let target = &self.actors[j];
        if !event.no_sp
            && origin != DamageOrigin::Deepsea
            && let Some(skill) = target.op.as_ref().and_then(|op| op.skill.as_ref())
            && skill.sp_type == SpType::Hurt
            && !(target.active
                && matches!(
                    skill.kind,
                    SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                ))
        {
            self.gain_skill_points(j, 1., SpSource::Hurt, SpGainOptions::default());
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
            self.hit_taken(j, Some(&event)); // dodged / blocked (a full shield notifies through HP)
        }
        // Mark a fully absorbed hit as cancelled. Effects
        // that exclude cancelled damage must still
        // distinguish full absorption from a partial shield.
        let hit_counted = damage > 0.0
            && (self.actors[j].flag(Flag::HitCount) || self.actors[j].flag(Flag::HitCountArts));
        let hit_rejected = hit_counted
            && !self.actors[j].flag(Flag::HitCount)
            && !matches!(kind, DamageType::Arts | DamageType::True);
        let hit_cancelled = hit_counted && (self.actors[j].flag(Flag::HitCancel) || hit_rejected);
        if (cancelled || hit_cancelled) && !stopped && !event.tags.contains(&CANCELLED) {
            event.tags.push(CANCELLED);
        }
        if !stopped && !hit_cancelled {
            self.on_damage_landing(j, &event, damage);
        }
        // Callbacks wait until HP loss and any resulting departure have settled.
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

#[test]
fn nation_bonus_rechecks_provider_life_on_each_hit() {
    let mut bonuses = NationBonuses {
        providers: vec![(0, 0.1), (1, 0.3), (2, 0.5)],
        scanned: 3,
    };
    let mut roster = [Actor::default(), Actor::default(), Actor::default()];
    // Another player's provider never counts.
    roster[2].fields.presence.set_alive(true);
    roster[2].field_owner = Some(1);
    roster[0].fields.presence.set_alive(true);
    roster[1].fields.presence.set_alive(false);
    assert_eq!(bonuses.strongest(&roster, None), 0.1);
    roster[1].fields.presence.set_alive(true);
    assert_eq!(bonuses.strongest(&roster, None), 0.3);
    roster[1].fields.presence.set_alive(false);
    assert_eq!(bonuses.strongest(&roster, None), 0.1);
    roster[0].fields.presence.set_alive(false);
    assert_eq!(bonuses.strongest(&roster, None), 0.);
}
