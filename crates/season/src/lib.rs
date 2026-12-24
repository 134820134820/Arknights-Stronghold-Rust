//! Season tables and versioned battle definitions.
pub mod bonds;
pub mod field;
pub mod gamedata;
pub mod pack;
pub mod spec_check;

use gamedata::Modes;
use pack::Pack;
use serde_json::{Map, Value};
use simcore_model::json::{js_number as number, js_truthy as truthy};
use std::{fs, path::Path, sync::Arc};

pub fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub fn entries(value: &Value) -> impl Iterator<Item = (&String, &Value)> {
    value.as_object().into_iter().flat_map(Map::iter)
}

pub fn int(value: &Value) -> Option<i32> {
    let n = value.as_f64()?;
    (n.fract() == 0. && n >= i32::MIN as f64 && n <= i32::MAX as f64).then_some(n as i32)
}

pub fn positive_int(value: &Value, default: i32) -> i32 {
    int(value).filter(|&n| n > 0).unwrap_or(default)
}

pub fn num(value: &Value, default: f64) -> f64 {
    value.as_f64().unwrap_or(default)
}

/// The season tables and battle definitions of one data directory:
/// `season/*.json` and `battle.json`.
pub struct Season {
    pub modes: Modes,
    pub pack: Arc<Pack>,
}

const TABLES: &[&str] = &[
    "config",
    "backups",
    "bands",
    "bonds",
    "bosses",
    "chess",
    "choices",
    "effects",
    "enemies",
    "factions",
    "garrisons",
    "items",
    "stages",
    "tokens",
    "tuning",
    "waves",
];

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|err| format!("{}: {err}", path.display()))
}

/// The Beast of the final assault. Older data packages lack the block volume its levels write.
const BEAST: &str = "enemy_2124_dyjsfg";

impl Season {
    pub const VERSION: &'static str = "act3autochess@V3_1_1";

    pub fn open(directory: &Path) -> Result<Self, String> {
        let folder = directory.join("season");
        let mut tables = Map::new();
        for &name in TABLES {
            let path = folder.join(format!("{name}.json"));
            let table: Value = serde_json::from_slice(&read(&path)?)
                .map_err(|err| format!("{}: {err}", path.display()))?;
            if table.as_object().is_none_or(Map::is_empty) {
                return Err(format!("{}: expected a non-empty object", path.display()));
            }
            tables.insert(name.to_owned(), table);
        }

        let raw = Value::Object(tables);
        validate_config(&raw["config"]).map_err(|err| format!("{}: {err}", folder.display()))?;
        let path = directory.join("battle.json");
        let pack = Pack::parse(&read(&path)?)
            .and_then(|pack| {
                pack.check_tables(&raw)?;
                Ok(pack)
            })
            .map_err(|err| format!("{}: {err}", path.display()))?;
        let mut levels = raw["waves"].as_object().into_iter().flat_map(Map::values);
        if !levels.any(|w| w["overrides"][BEAST]["stats"]["blockCnt"].is_number()) {
            eprintln!(
                "warning: waves.json: no blockCnt for {BEAST}: this data package is older than the program, so the \
                 Beast takes one block too many and bounty pages draw from outdated groups"
            );
        }
        Ok(Self {
            modes: Modes::new(Arc::new(raw)),
            pack: Arc::new(pack),
        })
    }

    pub fn raw(&self) -> &Arc<Value> {
        self.modes.raw()
    }
}

fn validate_config(config: &Value) -> Result<(), String> {
    if config["version"]["id"] != Season::VERSION {
        return Err(format!(
            "config.json: expected {}, got {}",
            Season::VERSION,
            config["version"]["id"]
        ));
    }
    let modes = config["modes"]
        .as_object()
        .filter(|m| !m.is_empty())
        .ok_or("config.json: no modes")?;
    for (id, mode) in modes {
        if mode["rounds"].as_object().is_none_or(Map::is_empty)
            || mode["enemyScale"].as_object().is_none_or(Map::is_empty)
        {
            return Err(format!("config.json: {id} missing rounds or enemyScale"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_wrong_versions_and_incomplete_modes() {
        let mut config = json!({"version": {"id": "act3autochess@V3_1"}, "modes": {}});
        assert!(
            validate_config(&config)
                .unwrap_err()
                .contains(Season::VERSION)
        );
        config["version"]["id"] = json!(Season::VERSION);
        assert!(validate_config(&config).unwrap_err().contains("no modes"));
        config["modes"]["solo"] = json!({"rounds": {"1": {}}});
        assert!(validate_config(&config).unwrap_err().contains("solo"));
        config["modes"]["solo"]["enemyScale"] = json!({"1": {}});
        validate_config(&config).unwrap();
    }

    #[test]
    fn missing_directory_does_not_fall_back_to_another_release() {
        let err = Season::open(Path::new("missing-release"))
            .err()
            .expect("must reject missing data");
        assert!(err.contains("missing-release") && err.contains("config.json"));
    }
}
