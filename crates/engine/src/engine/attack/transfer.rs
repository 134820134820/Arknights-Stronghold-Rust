use super::super::*;
use super::helpers::DamageOrigin;

pub(in crate::engine) const STEAD_SHARE: &str = "bond:stead:share";

impl hooks::HpDamage {
    pub fn reserve(
        &mut self,
        ratio: f64,
        tag: &'static str,
        apply: impl FnOnce(&mut Battle, f64, &[&'static str]) + 'static,
    ) -> f64 {
        if !(self.amount > 0. && ratio > 0.) || self.transfers.iter().any(|e| e.tag == tag) {
            return 0.;
        }
        if self.transfers.is_empty() {
            self.base = self.amount;
        }
        let amount = self.amount.min(self.base * ratio.min(1.));
        self.amount -= amount;
        self.transfers.push(hooks::HpTransfer {
            amount,
            tag,
            apply: Box::new(apply),
        });
        amount
    }
}

impl Battle {
    pub(super) fn settle_injury(
        &mut self,
        origin: DamageOrigin,
        j: usize,
        event: &mut DamageEvent,
        mut damage: f64,
    ) -> f64 {
        if damage > 0. {
            let mut hp = hooks::HpDamage {
                base: damage,
                amount: damage,
                transfers: Vec::new(),
            };
            self.on_hp_damage(j, event, &mut hp);
            if hp.amount.is_finite() {
                damage = hp.amount.clamp(0., damage);
            }
            if !hp.transfers.is_empty() {
                let mut tags = event.tags.clone();
                for entry in &hp.transfers {
                    if !tags.contains(&entry.tag) {
                        tags.push(entry.tag);
                    }
                }
                for entry in hp.transfers {
                    (entry.apply)(self, entry.amount, &tags);
                }
            }
        }
        if !self.actors[j].alive {
            return 0.;
        }

        self.apply_hp_decrease(Some(origin), j, event, damage)
    }

    pub(in crate::engine) fn shares_damage(&self, target: usize) -> bool {
        self.actors[target].is_operator() && self.owner_effects(target).is_some_and(|(effects, local)| {
            effects.state.get::<DamageShare>().is_some_and(|share| {
                share.members.get(local) != Some(&true) && share.ratio > 0.
            })
        })
    }

    pub(in crate::engine) fn apply_damage_share(
        &mut self,
        target: usize,
        event: &DamageEvent,
        hp: &mut hooks::HpDamage,
    ) {
        if event.tags.contains(&STEAD_SHARE) || !self.actors[target].is_operator() {
            return;
        }
        let slot = self.field_slot(target);
        let offset = self.field.players[slot].roster_start;
        let Some(share) = self.field_effects(slot).state.get::<DamageShare>() else {
            return;
        };
        if share.members.get(target - offset) == Some(&true) || share.ratio <= 0.0 {
            return;
        }
        let members: Vec<_> = share
            .members
            .iter()
            .enumerate()
            .filter_map(|(i, &member)| {
                let actor = offset + i;
                (member && self.actors[actor].alive).then_some(actor)
            })
            .collect();
        if members.is_empty() {
            return;
        }
        let (kind, attack_type) = (event.kind, event.attack_type);
        hp.reserve(share.ratio, STEAD_SHARE, move |battle, reserved, tags| {
            let amount = reserved / members.len() as f64;
            for member in members {
                let mut hit = DamageEvent::classified(
                    None, kind, amount,
                    DamagePath::NotApplicable,
                    attack_type,
                );
                hit.can_dodge = false;
                hit.tags = tags.to_vec();
                battle.resolve_event(DamageOrigin::Share, member, hit);
            }
        });
    }
}
