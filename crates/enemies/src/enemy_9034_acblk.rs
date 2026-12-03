use super::*;

#[derive(Debug)]
pub(super) struct Params {
    radius: f64,
    block: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        radius: input.talent_or("Aura.range_radius", 1.8),
        block: input.talent_or("Aura.block_cnt", -1.),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| spawn(battle.actor_mut(i), ability)),
    tick: Some(tick),
    ..Hooks::EMPTY
};

fn spawn(actor: &mut Actor, _: &EnemyAbility) {
    let mut buff = Buff::new(stealth::STEALTH_BUFF, Value::Null);
    buff.flags = json!({"stealth":true});
    buff.stealth_restore = 3.;
    buff.persist = true;
    actor.put(buff);
}

fn tick(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let &Params { radius, block } = ability.config().unwrap();
    let (x, y) = battle.actors()[i].position();
    for actor in battle.actors_mut() {
        if actor.body_near(x, y, radius) && actor.is_ally_aura_target() {
            let mut buff = Buff::new("reg:blockdown", json!({"blockCnt":block}));
            buff.left = 0.25 + 0.1;
            actor.put(buff);
        }
    }
}
