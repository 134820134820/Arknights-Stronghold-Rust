pub(super) use super::enemy_1161_tidmag::read;
use super::*;

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    // When the boat is destroyed, its crew continues along the remaining route.
    death: Some(|battle, source, _, _| {
        let (x, y) = battle.passable_center(source, true);
        battle.spawn_child_at(
            source,
            x,
            y,
            WaveChildSpawn {
                counted: true,
                offset: 0.1,
                ..Default::default()
            },
        );
    }),
    ..super::enemy_1161_tidmag::HOOKS
};
