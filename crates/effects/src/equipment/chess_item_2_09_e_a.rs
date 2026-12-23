use super::*;
use simcore_engine::engine::Battle;

#[derive(Clone, Copy, Debug)]
pub(super) struct FirstAid {
    pub(super) unit: usize,
    threshold: f64,
    ratio: f64,
}

pub(super) fn apply(unit: usize, _: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    if let Some(kit) = FirstAid::read(unit, p) {
        effects.add_seat_hook(EquipmentTimer::FirstAid(kit));
    }
}

pub(super) fn lend(b: &mut Battle, unit: usize, _: &str, p: &Value, scope: &shadow::ItemScope) {
    if let Some(kit) = FirstAid::read(unit, p) {
        kit.start(b, scope);
    }
}

impl FirstAid {
    fn read(unit: usize, p: &Value) -> Option<Self> {
        let ratio = n(&p["hp_ratio"]);
        (ratio > 0.).then_some(Self {
            unit,
            threshold: number(&p["check_hp_ratio"]).unwrap_or(0.5),
            ratio,
        })
    }

    pub(super) fn start(self, battle: &mut Battle, scope: &shadow::ItemScope) {
        let kit = self;
        let seen = std::cell::RefCell::new(HashSet::new());
        // The recipient is checked as soon as damage or healing is applied, before the next hit.
        let hook = battle.hooks_mut().on_modifier_applied.on(
            0,
            false,
            move |battle, _, _, target, _, _| {
                let carrier = &battle.actors()[kit.unit];
                let ally = &battle.actors()[target];
                if !carrier.alive
                    || ally.hp() <= 0.
                    || ally.hp_ratio() >= kit.threshold
                    || ally.field_seat() != carrier.field_seat()
                    || !battle.deployment_members(false).any(|(i, _)| i == target)
                    || !battle.in_current_range(kit.unit, target)
                {
                    return;
                }
                // Mark the target before healing. The heal itself dispatches this event.
                if !seen.borrow_mut().insert(target) {
                    return;
                }
                battle.heal(kit.unit, target, ally.max_hp() * kit.ratio, false);
            },
        );
        scope.on_dispose(move |_| hook.remove());
    }
}
