use super::skill_sp::ChargedStrike;
use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    let skill = match input.overrides["skills"].as_array() {
        Some(skills) => skills.iter().rfind(|s| s["prefabKey"] == "attackTwoTarget"),
        None => Some(&input.record["skill"]),
    };
    let sp = skill.map_or(0., |s| num(s, "spCost", 0.));
    if sp > 0. { sp } else { 2. }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_turn: Some(|b, i, a, own_only| {
        if !own_only {
            ChargedStrike::choose(b.actor_mut(i), *a.config::<f64>()?);
        }
        None
    }),
    attack_profile: Some(|a, _| EnemyAttackProfile {
        max_targets: ChargedStrike::selected(a).then_some(2),
        ..Default::default()
    }),
    after_attack: Some(|b, i, a, targets, _| {
        ChargedStrike::strike(b.actor_mut(i), *a.config::<f64>().unwrap(), targets);
    }),
    ..Hooks::EMPTY
};
