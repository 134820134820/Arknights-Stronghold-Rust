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

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, a| {
        let p = a.config::<Params>().unwrap();
        enemy_stat_aura::Aura {
            key: "ab:phalanx",
            radius: p.radius,
            targets: enemy_stat_aura::Targets::Phalanx,
            shared: None,
            mods: json!({"defFlat":p.defense}),
        }
        .install(b, i);
    }),
    tick_hidden: true,
    tick: Some(enemy_stat_aura::tick),
    before_tick: Some(before_tick),
    ..Hooks::EMPTY
};

fn before_tick(actor: &mut Actor, ability: &EnemyAbility) {
    if let Some(c) = ability.config::<Params>() {
        refraction::update(actor, c.res, false);
    }
}
