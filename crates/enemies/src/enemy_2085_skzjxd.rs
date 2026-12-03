use super::helpers::front_guard;
use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("Weakness.damage_resistance", 0.)
}

#[derive(Debug)]
struct Facing {
    direction: f64,
    elapsed: f64,
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let actor = battle.actor_mut(i);
        let mut buff = Buff::new("ab:unblockable", Value::Null);
        buff.flags = json!({"unblockable": true});
        buff.persist = true;
        actor.put(buff);
        actor.content_mut().insert(Facing {
            direction: -1.,
            elapsed: 0.,
        });
    }),
    tick: Some(|battle, i, _| {
        let actor = &mut battle.actors_mut()[i];
        let (x, _) = actor.position();
        let facing = actor.content_mut().get_mut::<Facing>().unwrap();
        facing.elapsed += DT;
        if facing.elapsed < 0.3 - 1e-9 {
            return;
        }
        facing.elapsed -= 0.3;
        let mut balance: i32 = 0;
        for ally in battle.actors() {
            if !ally.is_enemy()
                && !ally.is_summon()
                && !ally.is_device()
                && ally.is_alive()
                && !ally.is_hidden()
            {
                let dx = ally.position().0 - x;
                if dx.abs() > 1e-6 {
                    balance += if dx > 0. { 1 } else { -1 };
                }
            }
        }
        if balance != 0 {
            battle.actors_mut()[i]
                .content_mut()
                .get_mut::<Facing>()
                .unwrap()
                .direction = f64::from(balance.signum());
        }
    }),
    incoming: Some(|battle, i, ability, damage| {
        if let (Some(&cut), Some(facing)) = (
            ability.config::<f64>(),
            battle.actors()[i].content().get::<Facing>(),
        ) {
            front_guard(battle, i, damage, facing.direction, cut);
        }
    }),
    ..Hooks::EMPTY
};
