use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    (1. - input.talent_or("Talent1.damage_resistance", 0.25)).max(0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, a| {
        let scale = *a.config::<f64>().unwrap();
        enemy_stat_aura::Aura {
            key: "reg:ubba",
            radius: 1.7,
            targets: enemy_stat_aura::Targets::AllEnemies,
            shared: None,
            mods: json!({"physTakenMul":scale,"artsTakenMul":scale}),
        }
        .install(b, i);
    }),
    tick_hidden: true,
    tick: Some(enemy_stat_aura::tick),
    ..Hooks::EMPTY
};
