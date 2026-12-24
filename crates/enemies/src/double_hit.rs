use super::*;

#[derive(Clone, Debug)]
pub(super) struct PowerAttack {
    nth: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> PowerAttack {
    let skill = input.skill("PowerAttack");
    let sp = num(skill, "spCost", 0.);
    let scale = num(&skill["bb"], "atk_scale", 1.);
    PowerAttack {
        nth: if sp > 0. { sp + 1. } else { 3. }, // SP attacks charge it and the next one is powered; every third by default
        scale: if scale == 0. { 1. } else { scale },
    }
}

#[derive(Default, Debug)]
struct Strike {
    count: u32,
    scale: f64,
}

pub(super) const HOOKS: Hooks = Hooks {
    // Remember the strength of the current attack for its damage frame.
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
    // Scales the amount before defense.
    hit_out: Some(|battle, source, _, _, event| {
        if event.is_attack
            && let Some(strike) = battle.actors()[source].content().get::<Strike>()
        {
            event.amount *= strike.scale;
        }
    }),
    dealt: Some(|battle, source, target, _, _, _| {
        // The attack deals a second physical hit at the same scale.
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
    // The count advances only on a completed attack.
    after_attack: Some(|battle, source, _, _| {
        battle
            .actor_mut(source)
            .content_mut()
            .get_or_default::<Strike>()
            .count += 1;
    }),
    ..Hooks::EMPTY
};
