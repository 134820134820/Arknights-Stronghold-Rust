use super::*;
use simcore_engine::engine::Battle;
use simcore_engine::engine::{SpGainOptions, SpSource};

#[derive(Clone, Copy, Debug)]
struct Ration {
    unit: usize,
    sp_per_operator: f64,
}

pub(super) fn apply(i: usize, p: Option<&Value>, effects: &mut PlayerEffects) {
    let sp_per_operator = p.map_or(0., |p| n(&p["sp_each_person"]));
    if sp_per_operator > 0. {
        effects.add_seat_hook(Ration {
            unit: i,
            sp_per_operator,
        });
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_located.on(0, false, deploy);
}

fn deploy(battle: &mut Battle, unit: usize, initial: bool) {
    let Some((effects, local)) = battle.owner_effects(unit) else {
        return;
    };
    let rations: Vec<_> = effects
        .seat_hooks::<Ration>()
        .iter()
        .filter(|ration| ration.unit == local)
        .copied()
        .collect();
    if rations.is_empty() {
        return;
    }
    let carrier = &battle.actors()[unit];
    let others = battle
        .deployment_members(initial)
        .filter(|(i, ally)| {
            *i != unit
                && ally.field_seat() == carrier.field_seat()
                && (initial || !ally.is_hidden())
                && ally.bonds.iter().any(|bond| carrier.bonds.contains(bond))
        })
        .count();
    for ration in rations {
        battle.gain_skill_points(
            unit,
            ration.sp_per_operator * (1 + others) as f64,
            SpSource::Item,
            SpGainOptions::IGNORE_LOCK,
        );
    }
}
