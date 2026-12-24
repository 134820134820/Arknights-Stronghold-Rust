use super::*;
use simcore_model::combat::Status;

#[derive(Clone, Debug)]
pub(super) struct Params {
    every: f64,
    stun: f64,
    weakness_duration: f64,
    weakness_scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = match input.overrides["skills"].as_array() {
        Some(skills) => skills
            .iter()
            .rev()
            .find(|skill| skill["prefabKey"] == "StunAttack")
            .unwrap_or(&Value::Null),
        None => &input.record["skill"],
    };
    let sp = finite_or(&skill["spCost"], 0.);
    Params {
        every: if sp > 0. { sp + 1. } else { 3. },
        stun: finite_or(&skill["bb"]["stun"], 0.),
        weakness_duration: input.talent_or("Weak.weak[limit]", 0.),
        weakness_scale: input.talent_or("Weak.damage_scale", 1.),
    }
}

#[derive(Debug, Default)]
struct Strikes(f64);

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        // Statuses on it last half as long, permanently.
        let mut buff = Buff::new("ab:statusRes", json!({"statusResistance": 0.5}));
        buff.persist = true;
        battle.actor_mut(i).put(buff);
    }),
    after_attack: Some(|battle, i, ability, target| {
        let config = ability.config::<Params>().unwrap();
        let count = &mut battle.actors_mut()[i]
            .content_mut()
            .get_or_default::<Strikes>()
            .0;
        *count += 1.;
        if *count % config.every == 0. && config.stun > 0. {
            if let Some(&(target, deployment)) = target.first() {
                let ally = &battle.actors()[target];
                if ally.is_alive() && ally.deployment() == deployment {
                    battle.status(i, target, Status::Stun, config.stun);
                }
            }
        }
    }),
    taken: Some(|battle, i, ability, damage, amount| {
        let config = ability.config::<Params>().unwrap();
        if amount > 0. && config.weakness_duration > 0. && damage.tags.contains(&"terrain") {
            let mut buff = Buff::new(
                "ab:natureWeak",
                json!({"dmgTakenMul": config.weakness_scale}),
            );
            buff.left = config.weakness_duration;
            battle.actors_mut()[i].put(buff);
        }
    }),
    ..Hooks::EMPTY
};
