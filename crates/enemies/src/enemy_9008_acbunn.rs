use super::*;
use simcore_engine::engine::NoTarget;

pub(super) use super::stealth::read;

/// Every 0.3 s it looks whether its invisibility still stands and takes the other form, 1 without it and 0 with
/// it.
const LOOK: f64 = 0.3;

#[derive(Debug, Default)]
struct SinceLook(Beat);

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        block_free: true,
        no_air_targets: true,
        no_target: NoTarget::PlayOut,
        ..Default::default()
    }),
    lock_targets: Some(|battle, i, _, targets| {
        let actor = &battle.actors()[i];
        if !actor.stealthed() {
            return;
        }
        let radius = actor.enemy_definition().unwrap().range_radius;
        let mut current = battle.enemy_skill_targets(i, radius);
        current.retain(|&j| !battle.actors()[j].is_flying());
        current.truncate(3);
        if !current.is_empty() {
            *targets = current;
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, i, _| {
        let dt = battle.dt();
        let actor = battle.actor_mut(i);
        let since = &mut actor.content_mut().get_or_default::<SinceLook>().0;
        if !since.advance(dt, Cadence::delayed(LOOK)) {
            return;
        }
        let mode = usize::from(!actor.stealthed());
        actor.switch_enemy_mode(mode);
    }),
    ..stealth::HOOKS
};
