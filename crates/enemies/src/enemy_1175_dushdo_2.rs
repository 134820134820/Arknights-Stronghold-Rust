use super::*;
use simcore_engine::engine::Attr;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("traitAbility.base_attack_time", 0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        spawn(battle.actor_mut(i), ability);
        let faster = *ability.config::<f64>().unwrap();
        battle.hold_aura_on(i, Watch::ANYONE | Watch::PLACES, move |b| hold_sync(b, i, faster));
    }),
    ..Hooks::EMPTY
};

fn spawn(actor: &mut Actor, _: &EnemyAbility) {
    let mut buff = Buff::new("ab:stealth", Value::Null);
    buff.flags = json!({"stealth":true});
    buff.stealth_restore = 3.;
    buff.persist = true;
    actor.put(buff);
}

/// It attacks faster beside a guard.
fn hold_sync(battle: &mut Battle, i: usize, faster: f64) {
    let actor = &battle.actors()[i];
    let (x, y) = actor.position();
    // Each guard owns its own aura. A distant guard
    // cannot suppress the aura of a closer one.
    let nearby = actor.is_alive()
        && !actor.is_hidden()
        && battle.actors().iter().any(|peer| {
            matches!(peer.key(), "enemy_1174_duholy" | "enemy_1174_duholy_2")
                && ally_field::in_partner_range(peer, x, y)
        });
    battle.hold_stats(i, "ab:shadowSync", nearby.then(|| [(Attr::BatFlat, faster)]));
}
