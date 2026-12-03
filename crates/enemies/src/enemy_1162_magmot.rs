pub(super) use super::enemy_1161_tidmag::read;
use super::*;

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    death: Some(|battle, source, _, _| {
        let (x, y) = battle.actors()[source].position();
        battle.spawn_child_at(
            source,
            x,
            y,
            WaveChildSpawn {
                counted: true,
                ..Default::default()
            },
        );
    }),
    ..super::enemy_1161_tidmag::HOOKS
};
