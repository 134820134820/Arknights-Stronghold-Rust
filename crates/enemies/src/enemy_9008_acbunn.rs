use super::*;

pub(super) use super::stealth::read;

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        block_free: true,
        no_air_targets: true,
        ..Default::default()
    }),
    prepare_strike: Some(|battle, i, _, targets, _| {
        let actor = &battle.actors()[i];
        if !actor.stealthed() {
            return;
        }
        let radius = actor.enemy_definition().unwrap().range_radius;
        let mut current = battle.enemy_skill_targets(i, radius + 0.25);
        current.retain(|&j| !battle.actors()[j].is_flying());
        current.truncate(3);
        if !current.is_empty() {
            *targets = current;
        }
    }),
    ..stealth::HOOKS
};
