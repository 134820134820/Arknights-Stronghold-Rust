// Every few attacks, a strike that also stuns.
use super::skill_sp::ChargedStrike;
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct StrikeStun {
    pub(super) cost: f64,
    pub(super) duration: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> StrikeStun {
    let skill = match input.overrides["skills"].as_array() {
        Some(skills) => skills
            .iter()
            .rev()
            .find(|skill| skill["prefabKey"].as_str() == Some("stuncombat"))
            .unwrap_or(&Value::Null),
        None => &input.record["skill"],
    };
    let sp = skill["spCost"].as_f64().unwrap_or(0.0);
    StrikeStun {
        cost: if sp > 0.0 { sp } else { 2.0 },
        duration: finite_or(&skill["bb"]["stun"], 0.0),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_turn: Some(|b, i, a, own_only| {
        if !own_only {
            ChargedStrike::choose(b.actor_mut(i), a.config::<StrikeStun>()?.cost);
        }
        None
    }),
    after_attack: Some(after_strike),
    ..Hooks::EMPTY
};

fn after_strike(battle: &mut Battle, i: usize, ability: &EnemyAbility, target: &[(usize, u32)]) {
    let Some(&ability) = ability.config::<StrikeStun>() else {
        return;
    };
    apply(battle, i, ability, target);
}
pub(super) fn apply(battle: &mut Battle, i: usize, ability: StrikeStun, target: &[(usize, u32)]) {
    if ChargedStrike::strike(battle.actor_mut(i), ability.cost, target)
        && ability.duration > 0.
        && let Some((j, deployment)) = target.first().copied()
    {
        // A target redeployed by the hit itself is a new deployment and is spared.
        let caught = &battle.actors()[j];
        if caught.is_alive() && caught.deployment() == deployment {
            battle.status(i, j, simcore_model::combat::Status::Stun, ability.duration);
        }
    }
}
