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
                    for j in 0..b.actors().len() {
                        b.withdraw_strongest(j, "reg:blockdown", source);
                    }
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
    let (x, y) = battle.actors()[i].position();
    for j in 0..battle.actors().len() {
        let actor = &battle.actors()[j];
        if actor.is_enemy() {
            continue;
        }
        let inside = actor.overlaps_circle(x, y, radius) && actor.is_ally_aura_target();
        let held = actor
            .buffs()
            .iter()
            .any(|b| b.key == "reg:blockdown" && b.grants_from(i));
        if inside && !held {
            battle.apply_strongest(
                j,
                "reg:blockdown",
                f64::INFINITY,
                block,
                json!({"blockCnt":block}),
                Some(i),
            );
        } else if !inside && held {
            battle.withdraw_strongest(j, "reg:blockdown", i);
        }
    }
}
