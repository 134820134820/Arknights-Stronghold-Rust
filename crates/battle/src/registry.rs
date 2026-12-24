use simcore_engine::engine::Registry;

pub(crate) const CONTENT: Registry = Registry {
    unit: simcore_units::load,
    unit_hooks: simcore_units::install,
    effects: simcore_effects::prepare_player_rows,
    effect_hooks: simcore_effects::install_hooks,
    land: Some(simcore_effects::land),
    stage: simcore_stages::build,
    waves: simcore_enemies::REGISTRY,
};
