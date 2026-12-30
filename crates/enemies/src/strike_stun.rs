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
    hit_out: Some(|battle, i, target, ability, event| {
        if let Some(&ability) = ability.config::<StrikeStun>() {
            put(battle, i, target, ability, event);
        }
    }),
    after_attack: Some(|battle, i, ability, targets, _| {
        if let Some(ability) = ability.config::<StrikeStun>() {
            ChargedStrike::strike(battle.actor_mut(i), ability.cost, targets);
        }
    }),
    ..Hooks::EMPTY
};

/// The stun is an active buff of the attack: it is on the target before the damage.
pub(super) fn put(battle: &mut Battle, i: usize, target: usize, ability: StrikeStun, event: &DamageEvent) {
    if event.is_attack() && ability.duration > 0. && ChargedStrike::selected(&battle.actors()[i]) {
        battle.status(i, target, simcore_model::combat::Status::Stun, ability.duration);
    }
}
