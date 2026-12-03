use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct StrikeStun {
    every: f64,
    duration: f64,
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
        every: if sp > 0.0 { sp + 1.0 } else { 3.0 },
        duration: finite_or(&skill["bb"]["stun"], 0.0),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    after_attack: Some(after_strike),
    ..Hooks::EMPTY
};

#[derive(Debug, Default)]
struct Strikes(f64);

/// The attack hook runs after applying direct hits and queuing projectiles.
pub(super) fn after_attack(ability: StrikeStun, strikes: &mut f64, silenced: bool) -> Option<f64> {
    if silenced {
        return None;
    }
    *strikes += 1.0;
    (*strikes % ability.every == 0.0 && ability.duration > 0.0).then_some(ability.duration)
}

fn after_strike(battle: &mut Battle, i: usize, ability: &EnemyAbility, target: &[(usize, u32)]) {
    let Some(&ability) = ability.config::<StrikeStun>() else {
        return;
    };
    apply(battle, i, ability, target);
}
pub(super) fn apply(battle: &mut Battle, i: usize, ability: StrikeStun, target: &[(usize, u32)]) {
    let actor = &mut battle.actors_mut()[i];
    let silenced = actor.flag(Flag::Silence);
    let count = &mut actor.content_mut().get_or_default::<Strikes>().0;
    let stun = after_attack(ability, count, silenced);
    if let (Some(duration), Some((j, deployment))) = (stun, target.first().copied()) {
        // A target redeployed by the hit itself is a new deployment and is spared.
        let caught = &battle.actors()[j];
        if caught.is_alive() && caught.deployment() == deployment {
            battle.status(i, j, simcore_model::combat::Status::Stun, duration);
        }
    }
}
