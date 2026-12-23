use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> (f64, f64) {
    (
        a.talent_or("defup.range_radius", 2.5),
        a.talent_or("atkSpeedDown.attack_speed", 0.),
    )
}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, a| {
        let &(radius, aspd) = a.config::<(f64, f64)>().unwrap();
        enemy_stat_aura::Aura {
            key: "ab:frost",
            radius,
            targets: enemy_stat_aura::Targets::Operators,
            shared: Some(aspd),
            mods: json!({"aspdPct":aspd}),
        }
        .install(b, i);
    }),
    tick_hidden: true,
    tick: Some(enemy_stat_aura::tick),
    ..Hooks::EMPTY
};
