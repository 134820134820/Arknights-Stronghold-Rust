use super::*;
use simcore_engine::engine::hooks::StrikeProfile;

pub(super) fn read(input: AbilityInput<'_>) -> burn_hit::Params {
    burn_hit::Params {
        ratio: input.talent_or("0.attack@ep_damage_ratio", 0.),
        element: "neural",
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    // Immune to displacement from arrival.
    spawn: Some(|battle, enemy, _| {
        let mut buff = Buff::new("reg:steady", Value::Null);
        buff.persist = true;
        buff.flags = json!({"noDisplace": true});
        battle.actor_mut(enemy).put(buff);
    }),
    // The elemental damage added to its hits uses the shared after-damage hook.
    dealt: burn_hit::HOOKS.dealt,
    prepare_strike: Some(prefer_high_ground),
    ..Hooks::EMPTY
};

// High-ground operators in reach are attacked before the default target.
fn prefer_high_ground(
    battle: &mut Battle,
    enemy: usize,
    _: &EnemyAbility,
    targets: &mut Vec<usize>,
    _: &mut StrikeProfile,
) {
    let Some(definition) = battle.actors()[enemy].enemy_definition() else {
        return;
    };
    let radius = definition.range_radius;
    if let Some(target) = battle
        .enemy_skill_targets(enemy, radius)
        .into_iter()
        .find(|&target| !battle.low_ground(target) && !battle.actors()[target].flag(Flag::Camou))
    {
        targets.clear();
        targets.push(target);
    }
}
