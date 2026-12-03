use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    res: f64,
    radius: f64,
    defense: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        res: input.talent_or("refracting.magic_resistance", 0.),
        radius: input.record["radius"].as_f64().unwrap_or(1.5),
        defense: input.talent_or("auraDefup.def", 0.),
    }
}

pub(super) fn tick(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let Some(&Params {
        radius, defense, ..
    }) = ability.config::<Params>()
    else {
        return;
    };
    let a = &mut battle.actors_mut()[i];
    if !half_second_pulse(a) {
        return;
    }
    let (x, y) = a.position();
    let n = battle
        .actors()
        .iter()
        .enumerate()
        .filter(|(j, b)| {
            *j != i
                && matches!(b.key(), "enemy_1169_duphlx" | "enemy_1169_duphlx_2")
                && b.is_alive()
                && !b.is_hidden()
                && b.body_near(x, y, radius)
        })
        .count();
    if n > 0 {
        let mut f = Buff::new("ab:phalanx", json!({"defFlat":defense*n as f64}));
        f.left = 0.6;
        battle.actors_mut()[i].put(f);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    before_tick: Some(before_tick),
    ..Hooks::EMPTY
};

fn before_tick(actor: &mut Actor, ability: &EnemyAbility) {
    if let Some(c) = ability.config::<Params>() {
        refraction::update(actor, c.res);
    }
}
