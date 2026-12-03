use super::*;
use simcore_engine::engine::{Actor, Battle, Buff};

#[derive(Debug)]
struct RedeployStack {
    key: String,
    mul: f64,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let mul = (1.0 + n(&ctx.p["respawn_time"])).max(0.0);
    if mul == 1.0 {
        return true;
    }

    let key = format!("band:{}", ctx.id);
    // The historical first period used one persistent reduction; the current
    // season stacks the blackboard's respawn_time on each native deploy event.
    if ctx.data["season"] == "act1autochess" {
        let mut mods = Map::new();
        put(&mut mods, "redeployMul", mul);
        ctx.buff(effects, key, mods, false);
    } else {
        effects.add_seat_hook(RedeployStack { key, mul });
    }
    true
}

fn stack_on_deploy(battle: &mut Battle, i: usize, _: bool) {
    if !battle.actors()[i].is_operator() {
        return;
    }
    let Some((effects, _)) = battle.owner_effects(i) else {
        return;
    };
    let seat = battle.field_slot(i);
    for j in 0..effects.seat_hooks::<RedeployStack>().len() {
        let config = &battle.field_effects(seat).seat_hooks::<RedeployStack>()[j];
        let mut buff = Buff::new(&config.key, json!({"redeployMul":config.mul}));
        buff.persist = true;
        add_stack(battle.actor_mut(i), buff);
    }
}

fn add_stack(actor: &mut Actor, mut buff: Buff) {
    // Knockout retains the modifier. Only a successful deployment adds a stack;
    // replacement uses the new blackboard value for all stacks, like JS 'stack'.
    if let Some(current) = actor.buffs().iter().find(|b| b.key == buff.key) {
        buff.stacks += current.stacks;
        buff.seq = current.seq;
    }
    actor.put(buff);
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |b| {
        b.hooks_mut().on_deploy.on(0, false, stack_on_deploy);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use simcore_engine::engine::Attr;

    #[test]
    fn redeploy_time_stacks_multiplicatively_and_persists() {
        let mut actor = Actor::default();
        for (count, expected) in [(1, 0.5), (2, 0.25), (3, 0.125)] {
            let mut buff = Buff::new("band:band_emperor", json!({"redeployMul": 0.5}));
            buff.persist = true;
            add_stack(&mut actor, buff);
            assert_eq!(actor.buffs()[0].stacks, count);
            assert!(actor.buffs()[0].persist);
            assert_eq!(actor.mul(Attr::RedeployMul), expected);
        }
    }
}
