use serde_json::Value;
use simcore_engine::engine::Battle;
use simcore_season::{Season, pack::Pack};
use std::{path::PathBuf, sync::OnceLock};

#[path = "../../src/registry.rs"]
pub(crate) mod registry;

pub fn build(spec: &Value, data: &Value) -> Result<Battle, String> {
    Battle::with_registry(registry::CONTENT, spec, data, &data["effect"])
}

pub fn step(battle: &mut Battle) -> Result<(), String> {
    battle.advance_tick();
    match battle.fault() {
        Some(fault) => Err(format!("unsupported {fault}")),
        None => Ok(()),
    }
}

pub fn season() -> &'static Season {
    static DATA: OnceLock<Season> = OnceLock::new();
    DATA.get_or_init(|| {
        let directory = PathBuf::from(
            std::env::var_os("SIMCORE_DATA")
                .expect("Set SIMCORE_DATA to the directory containing tables and pack"),
        );
        Season::open(&directory).unwrap_or_else(|reason| panic!("{reason}"))
    })
}

pub fn pack() -> &'static Pack {
    &season().pack
}
