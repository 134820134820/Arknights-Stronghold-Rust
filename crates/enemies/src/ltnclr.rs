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
    elapsed: Beat,
    stacks: f64,
    /// Its attack is under way.
    casting: bool,
}

fn charge(actor: &mut Actor, ability: &EnemyAbility, blocked: bool) {
    let Some(boost) = ability.config::<Boost>() else {
        return;
    };
    let dt = actor.dt();
    let state = actor.content_mut().get_or_default::<Charge>();
    if !state.elapsed.advance(dt, Cadence::delayed(0.5)) || blocked {
        return;
    }
    state.stacks = (state.stacks + 1.).min(boost.cap);
    let mut buff = Buff::new(
        "reg:boost",
        json!({"atkFinal": boost.attack * state.stacks}),
    );
    buff.persist = true;
    actor.put(buff);
}

fn spend(actor: &mut Actor) {
    let state = actor.content_mut().get_or_default::<Charge>();
    state.stacks = 0.;
    state.casting = false;
    actor.remove("reg:boost");
}

fn casting(actor: &Actor) -> bool {
    actor.content().get::<Charge>().is_some_and(|c| c.casting)
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(|b, i, a| {
        let now = b.time();
        let actor = b.actor_mut(i);
        let blocked = actor.blocker().is_some();
        charge(actor, a, blocked);
        if casting(actor) && !actor.in_attack_state(now) {
            spend(actor);
        }
    }),
    // Charging continues while the enemy is hidden or waiting on its route.
    before_tick: Some(|actor, a| {
        if actor.is_hidden() {
            if casting(actor) {
                spend(actor);
            }
            let blocked = actor.blocker().is_some();
            charge(actor, a, blocked);
        }
    }),
    attack_begins: Some(|b, i, _| b.actor_mut(i).content_mut().get_or_default::<Charge>().casting = true),
    ..Hooks::EMPTY
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_period_blocked_skips_one_stack_and_stacks_cap() {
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

    #[test]
    fn a_blocked_poll_skips_the_stack_but_does_not_move_the_next_poll() {
        let boost = EnemyAbility::new(0, Boost { attack: 30., cap: 2. });
        let mut actor = Actor::default();
        for _ in 0..14 { charge(&mut actor, &boost, false); }
        charge(&mut actor, &boost, true);
        charge(&mut actor, &boost, false);
        assert!(actor.buffs().is_empty());
        for _ in 0..14 { charge(&mut actor, &boost, false); }
        assert_eq!(actor.attack(), 30.);
    }
}
