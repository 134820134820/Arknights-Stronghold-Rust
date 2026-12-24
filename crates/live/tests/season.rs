//! Whole matches and battles over everything the season has.
#[path = "season/audit.rs"]
mod audit;
#[path = "season/cover.rs"]
mod cover;
#[path = "season/enemy_traits.rs"]
mod enemy_traits;
#[path = "season/wave_sites.rs"]
mod wave_sites;

use serde_json::json;
use simcore_live::Port;
use simcore_season::Season;
use std::path::PathBuf;

fn data() -> PathBuf {
    std::env::var_os("SIMCORE_DATA").expect("set SIMCORE_DATA").into()
}

fn open() -> Season {
    Season::open(&data()).unwrap()
}

fn port() -> Port {
    let mut port = Port::default();
    port.request(&json!({"op": "open", "directory": data(), "clock": "device"})).unwrap();
    port
}
