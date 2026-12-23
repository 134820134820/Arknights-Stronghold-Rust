use super::helpers::ally_centres_in_circle;
use super::skill_sp::ChargedStrike;
use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    let sp = num(input.skill("aoeAttack"), "spCost", 0.);
    if sp > 0. { sp } else { 2. }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_turn: Some(|b, i, a, own_only| {
        if !own_only {
            ChargedStrike::choose(b.actor_mut(i), *a.config::<f64>()?);
        }
        None
    }),
    attack_profile: Some(|_, _| EnemyAttackProfile {
        radius: Some(1.5),
        ..Default::default()
    }),
    prepare_strike: Some(|battle, i, _, targets, _| {
        let actor = &battle.actors()[i];
        if !ChargedStrike::selected(actor) {
            return;
        }
        let (x, y) = actor.position();
        // The attack is an area hit centred on the drummer.
        let area: Vec<_> = ally_centres_in_circle(battle, i, x, y, 2.).collect();
        if !area.is_empty() {
            *targets = area;
        }
    }),
    after_attack: Some(|battle, i, a, targets| {
        ChargedStrike::strike(battle.actor_mut(i), *a.config::<f64>().unwrap(), targets);
    }),
    ..Hooks::EMPTY
};
