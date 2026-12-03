use super::*;

#[derive(Debug)]
pub(super) struct Blades {
    count: f64,
    spent_adjustment: f64,
    attack: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Blades {
    Blades {
        count: input.talent_or("DeadSpawn.cnt", 0.),
        spent_adjustment: input.talent_or("DeadSpawn.cnt_add", 0.),
        attack: input
            .talent("Atkup.atk")
            .or_else(|| input.talent("AtkUp.atk"))
            .unwrap_or(0.),
    }
}

#[derive(Debug, Default)]
struct BladeState {
    spent: f64,
    clear_cooldown: bool,
}

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    spawn: Some(|battle, i, ability| {
        let actor = battle.actor_mut(i);
        let blades = ability.config::<Blades>().unwrap();
        if blades.count > 0. && blades.attack != 0. {
            let mut buff = Buff::new("ab:blade", json!({"atkPct": blades.attack}));
            buff.persist = true;
            actor.put(buff);
        }
    }),
    after_attack: Some(|battle, source, ability, _| {
        let actor = battle.actor_mut(source);
        let state = actor.content_mut().get_or_default::<BladeState>();
        let count = ability.config::<Blades>().unwrap().count;
        if state.spent < count {
            state.spent += 1.;
            if state.spent >= count {
                state.clear_cooldown = true;
                actor.remove("ab:blade");
            }
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, source, _| {
        let actor = battle.actor_mut(source);
        if std::mem::take(
            &mut actor
                .content_mut()
                .get_or_default::<BladeState>()
                .clear_cooldown,
        ) {
            actor.reset_attack_cooldown();
        }
    }),
    death: Some(|battle, source, ability, _| {
        let actor = &battle.actors()[source];

        let blades = ability.config::<Blades>().unwrap();
        let spent = actor
            .content()
            .get::<BladeState>()
            .map_or(0., |state| state.spent);
        let count = (blades.count + blades.spent_adjustment * spent)
            .floor()
            .clamp(1., 20.) as usize;
        // enemy_dead_spawn[sfji] SummonEnemiesFollowMyRoute: _randomOffsetBound 0.5, _useRandomDelay,
        // _randomDelayRange 0.7, as the other DeadSpawn enemies (split.rs); not one row at once.
        super::split::scatter(battle, source, count);
    }),
    ..Hooks::EMPTY
};
