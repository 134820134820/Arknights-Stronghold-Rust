use super::*;
use simcore_engine::engine::{Actor, Battle, Buff};

#[derive(Clone, Debug)]
struct Scavenge {
    key: String,
    step: f64,
    cap: f64,
}

#[derive(Debug, Default)]
struct Stacks(f64);

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let step = n(&ctx.p["atk"]);
    if step > 0. {
        effects.add_seat_hook(Scavenge {
            key: format!("band:{}", ctx.id),
            step,
            cap: number(&ctx.p["max_stack_cnt"])
                .unwrap_or(10.)
                .floor()
                .max(1.),
        });
    }
    true
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    // This native event already means death(reason: 'killed') of an operator.
    // The reference's positive-priority revivals run before this band.
    hooks.on_ally_death.on(-1, false, scavenge);
}

fn scavenge(battle: &mut Battle, fallen: usize) {
    let Some((effects, _)) = battle.owner_effects(fallen) else {
        return;
    };
    let owner = battle.actors()[fallen].field_seat();
    for grant in effects.seat_hooks::<Scavenge>().to_vec() {
        for (i, actor) in battle.actors_mut().iter_mut().enumerate() {
            if i == fallen
                || !actor.is_alive()
                || actor.is_hidden()
                || actor.is_enemy()
                || actor.is_device()
                || actor.field_seat() != owner
            {
                continue;
            }
            grant.receive(actor);
        }
    }
}

impl Scavenge {
    fn receive(&self, actor: &mut Actor) {
        // The owner loses the buff on knockout, so the next grant starts a fresh count.
        let retained = actor.buffs().iter().any(|b| b.key == self.key);
        let stacks = &mut actor.content_mut().get_or_default::<Stacks>().0;
        *stacks = (if retained { *stacks + 1. } else { 1. }).min(self.cap);
        let buff = Buff::new(
            &self.key,
            Value::Object(modifiers(self.step * *stacks, 0., 0.)),
        );
        actor.put(buff);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn losing_the_buff_resets_only_its_owner() {
        let grant = Scavenge {
            key: "band:test".into(),
            step: 0.2,
            cap: 2.,
        };
        let mut actors = [Actor::default(), Actor::default()];
        for _ in 0..3 {
            for actor in &mut actors {
                grant.receive(actor);
            }
        }
        assert_eq!(actors[0].content().get::<Stacks>().unwrap().0, 2.);
        assert_eq!(actors[0].buffs().len(), 1);
        assert_eq!(actors[0].buffs()[0].stacks, 1); // Only the ATK modifier grows.
        assert!(!actors[0].buffs()[0].persist);
        actors[0].remove(&grant.key);
        for actor in &mut actors {
            grant.receive(actor);
        }
        assert_eq!(actors[0].content().get::<Stacks>().unwrap().0, 1.);
        assert_eq!(actors[1].content().get::<Stacks>().unwrap().0, 2.);
    }
}
