// Enemies whose HP is a number of hits.
use super::helpers::unblockable;
use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> bool {
    input.record["artsOnly"] == true
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| spawn(battle.actor_mut(i), ability)),
    supports_child: true,
    ..Hooks::EMPTY
};

fn spawn(actor: &mut Actor, ability: &EnemyAbility) {
    let supply = num(&actor.spawn_input()["mods"], "supplyHpMul", 1.);
    actor.set_base_hp(
        (actor.base_hp() / if supply > 0. { supply } else { 1. })
            .round()
            .max(1.),
    );
    actor.set_full();
    let hit_flag = if ability.config::<bool>() == Some(&true) {
        "hitCountArts"
    } else {
        "hitCount"
    };
    let mut buff = Buff::new("ab:hitCount", Value::Null);
    buff.persist = true;
    buff.flags = json!({hit_flag:true});
    actor.put(buff);
    unblockable(actor);
}
