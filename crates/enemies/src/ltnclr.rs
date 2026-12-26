use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Boost {
    attack: f64,
    cap: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Boost {
    Boost {
        attack: input.talent_or("atkboostCore.atk", 30.),
        cap: input.talent_or("atkboostCore.max_stack_count", 30.),
    }
}

#[derive(Debug, Default)]
struct Charge {
    elapsed: f64,
    stacks: f64,
}

fn charge(actor: &mut Actor, ability: &EnemyAbility, blocked: bool) {
    if blocked {
        return;
    }
    let Some(boost) = ability.config::<Boost>() else {
        return;
    };
    let dt = actor.dt();
    let state = actor.content_mut().get_or_default::<Charge>();
    state.elapsed += dt;
    if state.elapsed + 1e-9 < 0.5 {
        return;
    }
    state.elapsed -= 0.5;
    state.stacks = (state.stacks + 1.).min(boost.cap);
    let mut buff = Buff::new(
        "reg:boost",
        json!({"atkFinal": boost.attack * state.stacks}),
    );
    buff.persist = true;
    actor.put(buff);
}

fn after_attack(battle: &mut Battle, source: usize, _: &EnemyAbility, _: &[(usize, u32)]) {
    if !battle.actors()[source]
        .content()
        .get::<Charge>()
        .is_some_and(|c| c.stacks > 0.)
    {
        return;
    }
    let actor = &mut battle.actors_mut()[source];
    actor.content_mut().get_or_default::<Charge>().stacks = 0.;
    actor.remove("reg:boost");
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(|b, i, a| {
        let actor = b.actor_mut(i);
        let blocked = actor.blocker().is_some();
        charge(actor, a, blocked);
    }),
    // Charging continues while the enemy is hidden or waiting on its route.
    before_tick: Some(|actor, a| {
        if actor.is_hidden() {
            let blocked = actor.blocker().is_some();
            charge(actor, a, blocked);
        }
    }),
    after_attack: Some(after_attack),
    ..Hooks::EMPTY
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocking_pauses_the_partial_second_and_stacks_cap() {
        let boost = EnemyAbility::new(
            0,
            Boost {
                attack: 30.,
                cap: 2.,
            },
        );
        let mut actor = Actor::default();
        for _ in 0..7 {
            charge(&mut actor, &boost, false);
        }
        for _ in 0..30 {
            charge(&mut actor, &boost, true);
        }
        assert!(actor.buffs().is_empty());
        for _ in 0..8 {
            charge(&mut actor, &boost, false);
        }
        assert_eq!(actor.attack(), 30.);
        for _ in 0..60 {
            charge(&mut actor, &boost, false);
        }
        assert_eq!(actor.attack(), 60.);
    }
}
