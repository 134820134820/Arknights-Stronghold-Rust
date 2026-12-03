use super::*;

#[derive(Debug)]
pub(super) struct PowerAttack {
    nth: f64,
    scale: f64,
    element: Option<burn_hit::Params>,
}

pub(super) fn read(input: AbilityInput<'_>) -> PowerAttack {
    let skill = input.skill("PowerAttack");
    let sp = num(skill, "spCost", 0.);
    let scale = num(&skill["bb"], "atk_scale", 1.);
    PowerAttack {
        nth: if sp > 0. { sp + 1. } else { 3. },
        scale: if scale == 0. { 1. } else { scale },
        element: input.record["element"]
            .as_str()
            .map(|_| burn_hit::read(input)),
    }
}

#[derive(Default, Debug)]
struct Strike {
    count: u32,
    scale: f64,
}

pub(super) const HOOKS: Hooks = Hooks {
    // nthAttackPower.before tracks the current attack for the damage frame.
    before_attack: Some(|battle, source, ability| {
        let Some(config) = ability.config::<PowerAttack>() else {
            return;
        };
        let strike = battle
            .actor_mut(source)
            .content_mut()
            .get_or_default::<Strike>();
        strike.scale = if (strike.count + 1) as f64 % config.nth == 0. {
            config.scale
        } else {
            1.
        };
    }),
    // nthAttackPower.hitOut scales the amount before defense.
    hit_out: Some(|battle, source, _, _, event| {
        if event.is_attack
            && let Some(strike) = battle.actors()[source].content().get::<Strike>()
        {
            event.amount *= strike.scale;
        }
    }),
    dealt: Some(|battle, source, target, ability, _, _| {
        let Some(config) = ability.config::<PowerAttack>() else {
            return;
        };
        if let Some(element) = config.element {
            burn_hit::apply(battle, source, target, element);
            return;
        }
        let actor = &battle.actors()[source];
        if let Some(strike) = actor.content().get::<Strike>()
            && battle.actors()[target].is_alive()
        {
            let mut event = DamageEvent::new(
                Some(source),
                DamageType::Phys,
                actor.attack() * strike.scale,
            );
            event.can_dodge = false;
            event.tags.push("enemyAbility");
            battle.deal_damage(target, event);
        }
    }),
    // nthAttackPower.attack advances only on a completed attack.
    after_attack: Some(|battle, source, _, _| {
        battle
            .actor_mut(source)
            .content_mut()
            .get_or_default::<Strike>()
            .count += 1;
    }),
    ..Hooks::EMPTY
};
