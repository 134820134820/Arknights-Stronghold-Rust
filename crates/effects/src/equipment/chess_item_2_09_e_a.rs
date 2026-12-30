use super::*;
use simcore_engine::engine::Battle;

const AURA: &str = "acarm136";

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
        scope.hold(battle, kit.unit, move |battle, _| {
            let on = battle.actors()[kit.unit].alive;
            battle.aura_allies(kit.unit, AURA, on, |b, j| {
                let (carrier, ally) = (&b.actors()[kit.unit], &b.actors()[j]);
                ally.is_operator() && ally.field_seat() == carrier.field_seat() && b.in_current_range(kit.unit, j)
            });
        });
        let seen = std::cell::RefCell::new(HashSet::new());
        // The recipient is checked as soon as damage or healing is applied, before the next hit.
        let hook = battle.hooks_mut().on_modifier_applied.on(
            0,
            false,
            move |battle, _, _, target, _, _| {
                let ally = &battle.actors()[target];
                if !battle.actors()[kit.unit].alive
                    || !ally.alive
                    || ally.hp() <= 0.
                    || ally.hp_ratio() >= kit.threshold
                    || !battle.in_aura(kit.unit, AURA, target)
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
        scope.on_dispose(move |battle| {
            hook.remove();
            battle.aura_allies(kit.unit, AURA, false, |_, _| false);
        });
    }
}
