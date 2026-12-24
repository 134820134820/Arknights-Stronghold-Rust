use super::{Live, Season, Value, enemy_traits, json, wave_sites};
use serde::Deserialize;
use std::path::PathBuf;

/// One season and one followed match behind a JSON request interface.
#[derive(Default)]
pub struct Port {
    session: Option<(Season, Live)>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Setup {
    /// `clock` names the pace of battles. `device`, the pace of the game itself, is the only one.
    Open { directory: PathBuf, clock: String },
}

/// A table of one mode, worked out from the season alone.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Table {
    EnemyTraits { mode: String },
    WaveSites { mode: String },
}

impl Port {
    /// Answer one request: `open` first, then the tables and the `live_*` requests. An error leaves the match as it was.
    pub fn request(&mut self, request: &Value) -> Result<Value, String> {
        if request["op"].as_str().ok_or("expected a string op")? == "open" {
            if self.session.is_some() {
                return Err("session already open".into());
            }
            let Setup::Open { directory, clock } =
                Setup::deserialize(request).map_err(|e| e.to_string())?;
            if !directory.is_absolute() {
                return Err("directory must be absolute".into());
            }
            if clock != "device" {
                return Err("clock must be device".into());
            }
            let season = Season::open(&directory)?;
            let info = json!({
                "version": season.pack.version(),
                "clock": clock,
                "combat": simcore_season::gamedata::COMBAT_TIME_SCALE,
                "leader": simcore_season::gamedata::LEADER_TIME_SCALE,
            });
            self.session = Some((season, Live::default()));
            return Ok(info);
        }
        let (season, live) = self.session.as_mut().ok_or("call open first")?;
        if matches!(request["op"].as_str(), Some("enemy_traits" | "wave_sites")) {
            return match Table::deserialize(request).map_err(|e| e.to_string())? {
                Table::EnemyTraits { mode } => enemy_traits::table(season, &mode),
                Table::WaveSites { mode } => wave_sites::table(season, &mode),
            };
        }
        live.request(season, request)
    }

    /// Answer one JSON text with `{"ok":true,"data":…}` or `{"ok":false,"error":…}`.
    pub fn reply(&mut self, text: &[u8]) -> Value {
        let data = serde_json::from_slice(text)
            .map_err(|e| format!("invalid JSON: {e}"))
            .and_then(|request| self.request(&request));
        match data {
            Ok(data) => json!({"ok":true,"data":data}),
            Err(error) => json!({"ok":false,"error":error}),
        }
    }
}
