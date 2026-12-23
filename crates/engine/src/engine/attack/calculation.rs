use super::super::*;

impl Battle {
    /// The damage calculation still uses the live source and its modifiers; only applying the result skips
    /// the hit events.
    pub fn deal_skipped_damage(&mut self, target: usize, mut hit: DamageEvent) -> f64 {
        if !self.actors[target].alive {
            return 0.;
        }
        if hit.source.is_some() && hit.calculation == Calculation::Base {
            self.on_damage_calculate(target, &mut hit);
        }
        if hit.cancel {
            return 0.;
        }
        if hit.calculation != Calculation::Resolved {
            hit.amount = self.mitigated_hit_amount(target, &hit);
        }
        hit.amount *= hit.multiplier;
        self.apply_skipped_damage(target, &hit)
    }

    /// Damage after DEF or RES, before damage output multipliers and the target's injury effects.
    pub fn mitigated_hit_amount(&self, target: usize, hit: &DamageEvent) -> f64 {
        let source = hit.source.map(|i| &self.actors[i]);
        let target = &self.actors[target];
        match hit.kind {
            DamageType::Phys => hit.physical_damage(source, target, hit.amount),
            DamageType::Arts => hit.arts_damage(source, target, hit.amount, true),
            _ => hit.amount,
        }
    }

    /// Weakness compares the attack's unmodified input at the time of the hit.
    pub fn retype_weakness_hit(&self, target: usize, hit: &mut DamageEvent) {
        self.retype_weakness(target, hit, false);
    }

    pub(in crate::engine) fn retype_weakness(
        &self,
        target: usize,
        hit: &mut DamageEvent,
        include_target_arts: bool,
    ) {
        if matches!(hit.kind, DamageType::Phys | DamageType::Arts) {
            let source = hit.source.map(|i| &self.actors[i]);
            let target = &self.actors[target];
            let physical = hit.physical_damage(source, target, hit.amount);
            let arts = hit.arts_damage(source, target, hit.amount, include_target_arts);
            if arts > physical + 1e-9 {
                hit.kind = DamageType::Arts;
            } else if physical > arts + 1e-9 {
                hit.kind = DamageType::Phys;
            }
        }
    }
}

// Only weakness retyping needs both outcomes. The caller supplies the
// original attacker; credited HP loss intentionally has no defence penetration.
impl DamageEvent {
    pub(super) fn physical_damage(
        &self,
        source: Option<&Actor>,
        target: &Actor,
        amount: f64,
    ) -> f64 {
        let ignore = |key| source.map_or(0.0, |a| a.add(key));
        let defense = (target.s.def - (ignore(Attr::DefIgnoreFlat) + self.def_ignore_flat)).max(0.)
            * (1. - (ignore(Attr::DefIgnorePct) + self.def_ignore_pct).clamp(0., 1.));
        (amount - defense).max(0.05 * amount)
    }

    pub(super) fn arts_damage(
        &self,
        source: Option<&Actor>,
        target: &Actor,
        amount: f64,
        include_target_arts: bool,
    ) -> f64 {
        // The target's flat arts addition applies before resistance.
        let arts_input = if include_target_arts && self.calculation != Calculation::Resolved {
            amount + target.add(Attr::ArtsAttackAddition)
        } else {
            amount
        };
        let ignore = |key| source.map_or(0.0, |a| a.add(key));
        let res = (target.s.res - (ignore(Attr::ResIgnoreFlat) + self.res_ignore_flat)).max(0.)
            * (1. - (ignore(Attr::ResIgnorePct) + self.res_ignore_pct).clamp(0., 1.));
        (arts_input * (1. - res.min(100.) / 100.)).max(0.05 * arts_input)
    }
}
