use serde_json::{Map, Value};
use simcore_model::json::{js_number, list};

/// Settlement after the hooks have run. Extension fields are kept in their original order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BattleResult {
    players: Option<Map<String, Value>>,
    envelope: Value,
}

impl From<Value> for BattleResult {
    fn from(mut envelope: Value) -> Self {
        let players = envelope
            .get_mut("perPlayer")
            .and_then(Value::as_object_mut)
            .map(std::mem::take);
        Self { players, envelope }
    }
}

impl BattleResult {
    pub fn to_value(&self) -> Value {
        let mut value = self.envelope.clone();
        if let Some(players) = &self.players {
            value["perPlayer"] = Value::Object(players.clone());
        }
        value
    }
    pub fn seat(&self, id: &str) -> &Value {
        self.players
            .as_ref()
            .and_then(|p| p.get(id))
            .unwrap_or(&Value::Null)
    }
    pub fn unspawned(&self) -> &[Value] {
        list(&self.envelope["unspawned"])
    }
    pub fn seats(&self) -> impl Iterator<Item = &Value> {
        self.players.iter().flat_map(Map::values)
    }
    pub fn valid(&self) -> bool {
        self.players.is_some()
    }
    pub fn errors(&self) -> u32 {
        js_number(&self.envelope["errors"]).max(0.) as u32
    }
}

/// The field's players in launch order. Hooks may omit, reorder or add result rows.
#[derive(Clone, Debug)]
pub struct FieldSettlement {
    owners: Vec<String>,
    pub result: BattleResult,
}

impl FieldSettlement {
    pub fn new<'a>(result: BattleResult, owners: impl Iterator<Item = &'a str>) -> Self {
        Self {
            result,
            owners: owners.map(str::to_owned).collect(),
        }
    }

    pub fn ordered_seats(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.owners
            .iter()
            .map(|id| (id.as_str(), self.result.seat(id)))
    }
}

pub fn count_leaks(result: &Value) -> usize {
    list(&result["leaked"])
        .iter()
        .filter(|l| !l.is_null() && l["counted"] != false)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settlement_keeps_launch_order_with_missing_and_extra_rows() {
        let result = FieldSettlement::new(
            json!({"perPlayer":{"q":2,"extra":3}}).into(),
            ["p", "q"].into_iter(),
        );
        assert_eq!(
            result.ordered_seats().collect::<Vec<_>>(),
            [("p", &Value::Null), ("q", &json!(2))]
        );
        assert_eq!(result.result.to_value()["perPlayer"]["extra"], 3);
    }
}
