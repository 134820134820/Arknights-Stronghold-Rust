use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("traitAbility.base_attack_time", 0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| spawn(battle.actor_mut(i), ability)),
    tick: Some(tick),
    ..Hooks::EMPTY
};

fn spawn(actor: &mut Actor, _: &EnemyAbility) {
    let mut buff = Buff::new("ab:stealth", Value::Null);
    buff.flags = json!({"stealth":true});
    buff.stealth_restore = 3.;
    buff.persist = true;
    actor.put(buff);
}

fn tick(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let actor = battle.actor_mut(i);
    if !half_second_pulse(actor) {
        return;
    }
    let (x, y) = actor.position();
    let bat = actor.enemy_definition().unwrap().bat;
    let partner = battle.actors().iter().find(|peer| {
        matches!(peer.key(), "enemy_1174_duholy" | "enemy_1174_duholy_2")
            && peer.is_alive()
            && !peer.is_hidden()
            && peer.body_near(x, y, 3.)
    });
    if let Some(peer) = partner {
        let radius = peer
            .enemy_ability()
            .and_then(|a| a.config::<ally_field::Params>())
            .map_or(1.1, |p| p.radius);
        let (px, py) = peer.position();
        if bat > 0. && simcore_model::math::hypot(px - x, py - y) <= radius + 1e-9 {
            let mut buff = Buff::new(
                "ab:shadowSync",
                json!({"batPct":ability.config::<f64>().unwrap() / bat}),
            );
            buff.left = 0.6;
            battle.actor_mut(i).put(buff);
        }
    }
}
