use super::creation::is_creation;
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    delay: f64,
    boost: f64,
    cap: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        delay: input.talent_or("deathrattle.delay", 1.),
        boost: input.talent_or("aura.atk", 0.),
        cap: input.talent_or("aura.max_valid_stack_cnt", 6.),
    }
}

pub(super) fn tick(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let Some(&Params { boost, cap, .. }) = ability.config::<Params>() else {
        return;
    };
    if boost > 0. {
        let count = battle
            .actors()
            .iter()
            .filter(|a| a.is_alive() && is_creation(a))
            .count();
        let n = (count as f64).min(cap);
        if n > 0. {
            let mut b = Buff::new("reg:lord", json!({"atkPct":boost*n}));
            b.left = 0.35; // Short duration: the aura keeps refreshing it.
            battle.actors_mut()[i].put(b);
        } else {
            battle.actors_mut()[i].remove("reg:lord");
        }
    }
}

pub(super) fn death(battle: &mut Battle, parent: usize, ability: &EnemyAbility, _: Option<usize>) {
    let Some(&Params { delay, .. }) = ability.config::<Params>() else {
        return;
    };
    battle.replace_on_tile(parent, delay, 1, 0.1);
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    tick_hidden: true,
    death: Some(death),
    requires_child: true,
    ..Hooks::EMPTY
};
