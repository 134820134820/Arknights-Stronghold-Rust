use super::*;

#[derive(Clone, Debug)]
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
    spawn: Some(|battle, i, ability| {
        spawn(battle.actor_mut(i), ability);
        // Includes walking off the map, which also ends the aura.
        battle
            .hooks_mut()
            .on_death
            .on_owned(i, 0, false, |b, source| {
                if b.hook_owner() == Some(source) {
                    hold(b, source, 0., 0., false);
                }
            });
    }),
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
    hold(battle, i, radius, block, true);
}

fn hold(battle: &mut Battle, i: usize, radius: f64, block: f64, on: bool) {
    let (x, y) = battle.actors()[i].position();
    let covered = |battle: &Battle, j: usize| {
        let actor = &battle.actors()[j];
        on && actor.is_default_ally()
            && actor.is_alive()
            && !actor.is_hidden()
            && actor.overlaps_circle(x, y, radius)
    };
    let all = 0..battle.actors().len();
    battle.lease_strongest(all, "reg:blockdown", i, block, covered, |_, _| json!({"blockCnt":block}));
}
