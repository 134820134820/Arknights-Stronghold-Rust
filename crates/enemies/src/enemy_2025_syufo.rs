pub(super) use super::burn_hit::read;
use super::helpers::set_float;
use super::*;
use simcore_engine::engine::StatusEvent;

#[derive(Debug)]
struct Crawl;

const CRAWL_STUN: f64 = 0.5;

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, source, _| set_float(battle.actor_mut(source), true)),
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        melee: actor.content().get::<Crawl>().is_some(),
        no_air_targets: true,
        ..Default::default()
    }),
    dealt: super::burn_hit::HOOKS.dealt,
    status_applied: Some(|battle, source, _, status| {
        if !matches!(status.key(), "stun" | "freeze" | "sleep" | "groundbind") {
            return;
        }
        let actor = battle.actor_mut(source);
        if actor.content().get::<Crawl>().is_some() {
            return;
        }
        actor.content_mut().insert(Crawl);
        set_float(actor, false);
        battle.apply_status(None, source, StatusEvent::new(Status::Stun, CRAWL_STUN));
    }),
    ..Hooks::EMPTY
};
