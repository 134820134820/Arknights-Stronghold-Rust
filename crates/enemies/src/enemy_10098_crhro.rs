use super::helpers::elem;
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    neural: f64,
    duration: f64,
    invincible: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        neural: input.talent_or("inside.attack@ep_damage_ratio", 0.),
        duration: input.talent_or("reborn.duration", 0.),
        invincible: input.talent_or("reborn.invincible", 0.),
    }
}

#[derive(Debug)]
struct RebirthUsed;

// Rebirth restores full HP and starts a window of invincibility.
fn finish(actor: &mut Actor, p: &Params) {
    actor.finish_enemy_rebirth(1.);
    if p.invincible > 0. {
        let mut ward = Buff::new("ab:reborn:inv", Value::Null);
        ward.left = p.invincible;
        ward.flags = json!({"invulnerable": true});
        actor.put(ward);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    // Every attack that lands also deals neural injury.
    dealt: Some(|battle, source, target, ability, _, _| {
        if let Some(p) = ability.config::<Params>() {
            let amount = battle.actors()[source].attack() * p.neural;
            elem(battle, source, target, amount, "neural");
        }
    }),
    // The first knock-out triggers the rebirth instead.
    prevent_death: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return false;
        };
        let actor = battle.actor_mut(source);
        if actor.content().get::<RebirthUsed>().is_some() {
            return false;
        }
        actor.content_mut().insert(RebirthUsed);
        start_rebirth(battle, source, p.duration, None);
        if p.duration <= 0. {
            finish(battle.actor_mut(source), p);
        }
        true
    }),
    // The rebirth completes when its buff expires.
    buff_expired: Some(|battle, source, ability, key| {
        let actor = battle.actor_mut(source);
        if key == "ab:reborn"
            && actor.is_alive()
            && let Some(p) = ability.config::<Params>()
        {
            finish(actor, p);
        }
    }),
    ..Hooks::EMPTY
};
