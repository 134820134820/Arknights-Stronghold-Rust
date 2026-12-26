pub(super) use super::burn_hit::read;
use super::helpers::set_float;
use super::*;
use simcore_engine::engine::StatusEvent;

#[derive(Debug)]
struct Crawl;

const CRAWL_STUN: f64 = 0.5; // stun when it falls and starts to crawl

pub(super) const HOOKS: Hooks = Hooks {
    // It hovers from the start but still follows the walking path.
    spawn: Some(|battle, source, _| set_float(battle.actor_mut(source), true)),
    // It cannot attack flying allies, and once crawling it attacks only its blocker.
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        melee: actor.content().get::<Crawl>().is_some(),
        no_air_targets: true,
        ..Default::default()
    }),
    dealt: super::burn_hit::HOOKS.dealt,
    // The first stun, freeze, sleep or bind brings it down to crawl for good.
    status_applied: Some(|battle, source, _, status| {
        if !matches!(status.key(), "stun" | "freeze" | "sleep" | "groundbind") {
            return;
        }
        let actor = battle.actor_mut(source);
        if actor.content().get::<Crawl>().is_some() {
            return;
        }
        actor.content_mut().insert(Crawl);
        actor.switch_enemy_mode(1);
        set_float(actor, false);
        battle.apply_status(None, source, StatusEvent::new(Status::Stun, CRAWL_STUN));
    }),
    ..Hooks::EMPTY
};
