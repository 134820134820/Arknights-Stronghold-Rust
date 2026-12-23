use super::*;

#[derive(Debug)]
struct LastPulse(f64);

impl Default for LastPulse {
    fn default() -> Self {
        Self(f64::NEG_INFINITY)
    }
}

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
                && !a.is_enemy()
                && !a.is_hidden()
                && !a.is_device()
                && a.overlaps_circle(x, y, radius))
            .then_some(i)
        })
        .collect()
}

impl WaveTimer for Zone {
    fn fire(&mut self, battle: &mut Battle) -> Option<f64> {
        let now = battle.time();
        for j in targets(battle, self.x, self.y, self.radius) {
            let a = &battle.actors()[j];
            let last = a
                .content()
                .get::<LastPulse>()
                .map_or(f64::NEG_INFINITY, |p| p.0);
            if now - last < 1. - 1e-6 {
                continue;
            }
            let amount = if battle.low_ground(j) {
                self.low
            } else {
                self.high
            };
            if amount > 0. {
                battle.actors_mut()[j].content_mut().insert(LastPulse(now));
                battle.zone_damage(self.source, j, amount);
            }
        }
        self.left -= 1.;
        (self.left > 1e-6).then_some(1.)
    }
}
