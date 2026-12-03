use super::helpers::area_allies;
use super::*;

#[derive(Debug, Default)]
struct Strikes(u32);

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    let sp = num(input.skill("aoeAttack"), "spCost", 0.);
    if sp > 0. { sp + 1. } else { 3. }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        radius: Some(1.5),
        ..Default::default()
    }),
    prepare_strike: Some(|battle, i, ability, targets, _| {
        let actor = &battle.actors()[i];
        let n = actor.content().get::<Strikes>().map_or(0, |s| s.0);
        if actor.flag(Flag::Silence) || (n + 1) as f64 % ability.config::<f64>().unwrap() != 0. {
            return;
        }
        let (x, y) = actor.position();
        let area: Vec<_> = area_allies(battle, i, x, y, 2.).collect();
        if !area.is_empty() {
            *targets = area;
        }
    }),
    after_attack: Some(|battle, i, _, _| {
        let actor = battle.actor_mut(i);
        if !actor.flag(Flag::Silence) {
            actor.content_mut().get_or_default::<Strikes>().0 += 1;
        }
    }),
    ..Hooks::EMPTY
};
