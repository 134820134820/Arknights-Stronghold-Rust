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
        let mut seen = HashSet::new();
        scope.every(battle, kit.unit, 0.25, true, move |battle, _| {
            if battle.actors()[kit.unit].alive {
                let seat = battle.actors()[kit.unit].field_seat();
                let targets: Vec<_> = battle
                    .deployment_members(false)
                    .map(|(index, _)| index)
                    .collect();
                for target in targets {
                    let ally = &battle.actors()[target];
                    if ally.field_seat() == seat
                        && battle.in_current_range(kit.unit, target)
                        && ally.hp_ratio() < kit.threshold
                        && seen.insert(target)
                    {
                        battle.heal(kit.unit, target, ally.max_hp() * kit.ratio, false);
                    }
                }
            }
        });
    }
}
