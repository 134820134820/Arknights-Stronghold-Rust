use super::creation::is_creation;
use super::*;
use simcore_engine::engine::Attr;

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

/// It grows with the number of creations on the field.
fn spawn(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let Some(&Params { boost, cap, .. }) = ability.config::<Params>() else {
        return;
    };
    if boost <= 0. {
        return;
    }
    battle.hold_aura_on(i, Watch::ANYONE, move |b| {
        let count = b.actors().iter().filter(|a| a.is_alive() && is_creation(a)).count();
        let n = if b.actors()[i].is_alive() { (count as f64).min(cap) } else { 0. };
        b.hold_stats(i, "reg:lord", (n > 0.).then(|| [(Attr::AtkPct, boost*n)]));
    });
}

pub(super) fn death(battle: &mut Battle, parent: usize, ability: &EnemyAbility, _: Option<usize>) {
    let Some(&Params { delay, .. }) = ability.config::<Params>() else {
        return;
    };
    battle.replace_on_tile(parent, delay, 1, 0.1, false);
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(spawn),
    death: Some(death),
    requires_child: true,
    ..Hooks::EMPTY
};
