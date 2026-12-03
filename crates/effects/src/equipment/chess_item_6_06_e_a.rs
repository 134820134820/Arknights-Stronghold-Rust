use super::*;
use simcore_engine::engine::{Battle, StatusEvent};
use simcore_model::combat::Status;

#[derive(Clone, Copy, Debug)]
struct GuardSystem {
    unit: usize,
    duration: f64,
    radius: f64,
}

pub(super) fn apply(unit: usize, _: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let (duration, radius) = (n(&p["attract_duration"]), n(&p["range_radius"]));
    // The sibling ability is a marker with no attract parameters.
    if duration > 0.0 && radius > 0.0 {
        effects.add_seat_hook(GuardSystem {
            unit,
            duration,
            radius,
        });
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_skill_start.on(0, false, |battle, unit, _| {
        if !battle.actors()[unit].is_alive() {
            return;
        }
        let Some((effects, local)) = battle.owner_effects(unit) else {
            return;
        };
        for mut effect in effects.seat_hooks::<GuardSystem>().to_vec() {
            if effect.unit == local {
                effect.unit = unit;
                attract(battle, effect);
            }
        }
    });
}

fn attract(battle: &mut Battle, effect: GuardSystem) {
    let (x, y) = battle.actors()[effect.unit].position();
    // enemiesInRadius keeps spawn order and includes stealthed enemies.
    let targets: Vec<_> = battle
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, actor)| {
            // acarm148 CreateBuffInCircleRange: side ENEMY, motion ALL, ignoreTargetFree false.
            crate::foe_aoe_candidate(actor) && actor.body_near(x, y, effect.radius)
        })
        .map(|(i, _)| i)
        .collect();
    let mut event = StatusEvent::new(Status::Attract, effect.duration);
    event.point = Some(battle.actors()[effect.unit].tile());
    for target in targets {
        battle.apply_status(Some(effect.unit), target, event);
    }
}
