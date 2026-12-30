//! Canonical fields of the JSON battle spec. Field recognition and runtime support are independent.
//! The engine still validates the value and rejects unsupported combinations.
use serde_json::Value;

/// A melee operator whose trait reads "可以放置于远程位" counts as able to stand on ranged tiles
/// wherever it stands.
pub fn place_on_ranged(def: &Value) -> bool {
    let text = |t: &Value| {
        t.as_str()
            .or_else(|| t["desc"].as_str())
            .is_some_and(|t| t.contains("可以放置于远程位"))
    };
    def["placeOnRanged"] == true || text(&def["trait"])
}

/// Bonds from the resolved unit definition, including runtime DIY definitions.
pub fn resolved_unit_bonds(definition: &Value) -> Option<&Vec<Value>> {
    definition["bonds"]
        .as_array()
        .or_else(|| definition["raw"]["bonds"].as_array())
}

pub const TOP: &[&str] = &[
    "v",
    "battleId",
    "fieldId",
    "round",
    "bossId",
    // Selects route previews for spawn timing and the wave's boss branches.
    "waveId",
    // The caller checks this against the loaded season.
    "version",
    "kind",
    "seed",
    "modeId",
    "stageId",
    "rect",
    "timeLimit",
    "players",
    "spawns",
    "routes",
    "flags",
    "enemyOverrides",
    "content",
    "boss",
];
pub const FLAGS: &[&str] = &[
    "layerGainsEnabled",
    "dpInit",
    "dpPerSec",
    "dpMax",
    "startOpCooldown",
    "leadIn",
    "enemyScale",
];
pub const PLAYER: &[&str] = &[
    // Determines normal battle offsets and identifies participants and their map commands.
    "seat",
    "playerId",
    "side",
    "colOffset",
    "rowOffset",
    "coords",
    "deploymentOrderSorted",
    "units",
    "commandReserves",
    "commandEffectId",
    "commandMarks",
    "bondEffectOverrides",
    "bonds",
    "bandId",
    "playerEffects",
    "deviceOverrides",
    "contentInfo",
    "bench",
];
pub const UNIT: &[&str] = &[
    "uid",
    "kind",
    "chessId",
    "tokenId",
    "row",
    "col",
    "dir",
    "abs",
    "items",
    "skillIndex",
    "moduleId",
    "standIn",
    "diy",
    "potential",
    "cultivate",
    "carryState",
    "ownerUid",
    "isInBattle",
    "commandLayerCapBonus",
];
pub const SPAWN: &[&str] = &[
    // Index of the template SPAWN action, used for automatic route previews.
    "actionIndex",
    // preview and inTotal are display only.
    "preview",
    "inTotal",
    "time",
    "enemyKey",
    "routeIndex",
    "route",
    "count",
    "interval",
    "mods",
    "ownerPlayerId",
    "sourcePlayerId",
    "bounty",
    "tag",
    "pos",
    "countInTotal",
];
pub const SPAWN_MODS: &[&str] = &[
    // slot, bountyId and bountyCoins are carried, never interpreted.
    "slot",
    "bountyId",
    "bountyCoins",
    "hpMul",
    "atkMul",
    "defMul",
    "resMul",
    "speedMul",
    "aspdAdd",
    "supplyHpMul",
];
/// `tempLayers`: temporary layers already held (联防 after the own battle).
pub const BOND: &[&str] = &["count", "active", "tier", "layers", "tempLayers"];
pub const CONTENT_INFO: &[&str] = &[
    "round",
    "kind",
    "shopLevel",
    "funds",
    "handUnits",
    "handChess",
    "handPieces",
    "roundStats",
    "matchBands",
    "mapCommands",
    "globalMapEffects",
    "teammates",
];
/// An active command or an explicit global map grant, with its condition seat.
pub const MAP_SOURCE: &[&str] = &["seat", "bandId", "effectId", "goldenChess"];
pub const MARK: &[&str] = &[
    "id",
    "round",
    "uid",
    "layerCapBonus",
    "prepApplied",
    "healPlayerId",
    "heal",
    "persistent",
    "row",
    "col",
    "tag",
    "itemId",
    "event",
    "count",
    "enemyId",
    "coin",
];

/// Nested records consumed by the boss and cross-field implementations.
pub const BOSS: &[&str] = &["poolHp", "poolMax", "firstGroup"];
const CARRY_STATE: &[&str] = &["down", "hpPct", "sp", "respawnProgress"];

/// One unit's state carried from one battle phase to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CarryState {
    pub down: bool,
    pub hp_pct: Option<f64>,
    pub sp: Option<f64>,
    /// How much of the redeployment time a downed operator has waited, 0 to 1.
    pub respawn_progress: Option<f64>,
}

impl CarryState {
    pub fn parse(value: &serde_json::Value) -> Result<Self, String> {
        if value.is_null() {
            return Ok(Self::default());
        }
        let fields = value.as_object().ok_or("spec value unit.carryState")?;
        if let Some(key) = fields
            .keys()
            .find(|key| !CARRY_STATE.contains(&key.as_str()))
        {
            return Err(format!("spec field unit.carryState.{key}"));
        }
        if !value["down"].is_null() && !value["down"].is_boolean() {
            return Err("spec value unit.carryState.down".into());
        }
        let number = |key: &str| {
            let field = &value[key];
            if field.is_null() {
                Ok(None)
            } else {
                field
                    .as_f64()
                    .filter(|n| n.is_finite())
                    .map(Some)
                    .ok_or_else(|| format!("spec value unit.carryState.{key}"))
            }
        };
        Ok(Self {
            down: value["down"] == true,
            hp_pct: number("hpPct")?,
            sp: number("sp")?,
            respawn_progress: number("respawnProgress")?,
        })
    }
}

pub fn device_switch_on(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(v) => v.as_f64() != Some(0.),
        Value::String(v) => !matches!(v.as_str(), "0" | "" | "false"),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// What decides a device switch: the players in field order, the kind of field and the global settings.
#[derive(Clone, Copy)]
pub struct DeviceOwners<'a> {
    pub players: &'a [Value],
    pub final_field: bool,
    pub global: &'a Value,
}

pub fn device_override(owners: DeviceOwners<'_>, device: &Value) -> Option<bool> {
    let alias = device["raw"]["alias"]
        .as_str()
        .or_else(|| device["alias"].as_str());
    if let Some(alias) = alias.filter(|v| v.contains('#')) {
        let players = owners.players;
        let half = device["col"].as_i64().unwrap_or(0) >= 11;
        let owner = players
            .iter()
            .find(|p| {
                let mirrored = owners.final_field && p["side"] == "R";
                let right = mirrored || p["colOffset"].as_i64().unwrap_or(0) >= 8;
                right == half
            })
            .or(players.first());
        let override_value = owner.and_then(|p| {
            crate::json::list(&p["playerEffects"])
                .iter()
                .rev()
                .find_map(|e| e["params"].get(alias))
                .or_else(|| p["deviceOverrides"].get(alias))
        });
        if let Some(value) = override_value.or_else(|| owners.global.get(alias)) {
            return Some(device_switch_on(value));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn carry_keeps_fractional_hp_and_explicit_zero_sp() {
        assert_eq!(
            CarryState::parse(&json!({"down": true, "hpPct": 0.002, "sp": 0})),
            Ok(CarryState {
                down: true,
                hp_pct: Some(0.002),
                sp: Some(0.),
                respawn_progress: None
            })
        );
        assert!(CarryState::parse(&json!({"hpPct": "0.5"})).is_err());
    }
}
