use super::super::*;

impl Battle {
    pub fn mitigated_hit_amount(&self, target: usize, hit: &DamageEvent) -> f64 {
        let (physical, arts) = self.mitigated_phys_arts(target, hit.source, hit, hit.amount, true);
        match hit.kind {
            DamageType::Phys => physical,
            DamageType::Arts => arts,
            _ => hit.amount,
        }
    }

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
            let (physical, arts) =
                self.mitigated_phys_arts(target, hit.source, hit, hit.amount, include_target_arts);
            if arts > physical + 1e-9 {
                hit.kind = DamageType::Arts;
            } else if physical > arts + 1e-9 {
                hit.kind = DamageType::Phys;
            }
        }
    }

    pub(super) fn mitigated_phys_arts(
        &self,
        target: usize,
        source: Option<usize>,
        event: &DamageEvent,
        amount: f64,
        include_target_arts: bool,
    ) -> (f64, f64) {
        let a = source.map(|i| &self.actors[i]);
        let t = &self.actors[target];
        let arts_input = if include_target_arts && event.calculation != Calculation::Resolved {
            amount + t.add(Attr::ArtsAttackAddition)
        } else {
            amount
        };
        let ignore = |key| a.map_or(0.0, |a| a.add(key));
        let defense = (t.s.def - (ignore(Attr::DefIgnoreFlat) + event.def_ignore_flat)).max(0.)
            * (1. - (ignore(Attr::DefIgnorePct) + event.def_ignore_pct).clamp(0., 1.));
        let res = (t.s.res - (ignore(Attr::ResIgnoreFlat) + event.res_ignore_flat)).max(0.)
            * (1. - (ignore(Attr::ResIgnorePct) + event.res_ignore_pct).clamp(0., 1.));
        let physical = (amount - defense).max(0.05 * amount);
        let arts = (arts_input * (1. - res.min(100.) / 100.)).max(0.05 * arts_input);
        (physical, arts)
    }
}
