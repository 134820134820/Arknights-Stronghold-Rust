use super::*;
use simcore_engine::engine::OnExit;

#[derive(Debug)]
struct LastPulse(u32, f64);

#[derive(Debug)]
pub(super) struct Zone {
    pub source: usize,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub left: f64,
    pub low: f64,
    pub high: f64,
}

// Collected before any damage is dealt, so an ally revived by a damage callback is not hit by the same
// pulse.
pub(super) fn targets(battle: &Battle, x: f64, y: f64, radius: f64) -> Vec<usize> {
    battle
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            (a.is_alive()
                && a.is_default_ally()
                && !a.is_hidden()
                && a.overlaps_circle(x, y, radius))
            .then_some(i)
        })
        .collect()
}

impl Zone {
    pub fn start(self, battle: &mut Battle) {
        let Self { source, x, y, radius, left, low, high } = self;
        battle.periodic_ground(
            left,
            Cadence::delayed(1.),
            OnExit::IgnoreDuringHitLock(1.),
            move |b| targets(b, x, y, radius),
            move |battle, j| {
                let now = battle.time();
                let a = &battle.actors()[j];
                let deployment = a.deployment();
                if a.content().get::<LastPulse>().is_some_and(|p| {
                    p.0 == deployment && now - p.1 < 1. - 1e-6
                }) {
                    return;
                }
                let amount = if battle.low_ground(j) { low } else { high };
                if amount > 0. {
                    battle.actors_mut()[j].content_mut().insert(LastPulse(deployment, now));
                    battle.zone_damage(source, j, amount);
                }
            },
        );
    }
}
