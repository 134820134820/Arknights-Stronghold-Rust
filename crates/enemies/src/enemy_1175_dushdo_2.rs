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
    // Each guard owns its own aura. A distant guard
    // cannot suppress the aura of a closer one.
    let nearby = battle.actors().iter().any(|peer| {
        matches!(peer.key(), "enemy_1174_duholy" | "enemy_1174_duholy_2")
            && ally_field::in_partner_range(peer, x, y)
    });
    if nearby {
        let mut buff = Buff::new(
            "ab:shadowSync",
            json!({"batFlat":ability.config::<f64>().unwrap()}),
        );
        buff.left = 0.6;
        battle.actor_mut(i).put(buff);
    }
}
