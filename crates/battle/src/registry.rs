use simcore_engine::engine::Registry;

pub(crate) const CONTENT: Registry = Registry {
    unit: simcore_units::from_data,
    unit_hooks: simcore_units::install,
    effects: simcore_effects::prepare_player_rows,
    effect_hooks: simcore_effects::install_hooks,
    late_garrisons: Some(simcore_effects::install_late_garrison),
    stage: simcore_stages::build,
    waves: simcore_enemies::REGISTRY,
};
