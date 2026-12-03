use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    count: usize,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        count: input.talent_or("DeadSpawn.cnt", 0.).floor().clamp(0., 8.) as usize,
    }
}

pub(super) fn death(battle: &mut Battle, parent: usize, ability: &EnemyAbility, _: Option<usize>) {
    if let Some(&Params { count }) = ability.config::<Params>() {
        scatter(battle, parent, count);
    }
}

// Template enemy_dead_spawn[*] SummonEnemiesFollowMyRoute: _randomOffsetBound 0.5, _useRandomDelay,
// _randomDelayRange 0.7. Each child draws its own x, y offset and delay.
pub(super) fn scatter(battle: &mut Battle, parent: usize, count: usize) {
    let (x, y) = battle.actors()[parent].position();
    for _ in 0..count {
        let px = x + (battle.rng_draw() - 0.5);
        let py = y + (battle.rng_draw() - 0.5);
        let (px, py) = if battle.ground_at(px, py) {
            (px, py)
        } else {
            (x, y)
        };
        let delay = battle.rng_draw() * 0.7;
        battle.schedule_wave(delay, Scatter(parent, px, py), true);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    death: Some(death),
    requires_child: true,
    ..Hooks::EMPTY
};

#[derive(Debug)]
struct Scatter(usize, f64, f64);
impl WaveTimer for Scatter {
    fn fire(&mut self, battle: &mut Battle) -> Option<f64> {
        battle.spawn_child_at(
            self.0,
            self.1,
            self.2,
            WaveChildSpawn {
                counted: true,
                ..Default::default()
            },
        );
        None
    }
}
