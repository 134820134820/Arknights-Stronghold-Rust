use serde_json::{Map, Value};
use simcore_model::json::{js_number, js_truthy, list};

/// Post-hook settlement. Keep extension fields and their original order for replay.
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
    pub fn recording(&self) -> Value {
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
    pub fn has_errors(&self) -> bool {
        js_truthy(&self.envelope["errors"])
    }
    pub fn synthetic(&self) -> &Value {
        &self.envelope["synthetic"]
    }
    pub fn cleared(&self) -> bool {
        self.envelope["reason"] == "cleared"
    }
    pub fn leaks(&self, id: &str) -> usize {
        count_leaks(self.seat(id))
    }
    pub fn score_for(&self, id: &str) -> Option<SeatScore> {
        let row = self.seat(id);
        if js_truthy(self.synthetic()) || !row.is_object() {
            return None;
        }
        let amount = |v: &Value| {
            let n = js_number(v);
            if n.is_nan() { 0. } else { n }
        };
        Some(SeatScore {
            leaks: self.leaks(id),
            boss: js_number(&row["bossDamage"]).max(0.),
            killed: amount(&row["killed"]),
            gain: row["layerGains"]
                .as_object()
                .into_iter()
                .flat_map(Map::iter)
                .map(|(_, v)| amount(v))
                .fold(0., |sum, amount| sum + amount),
        })
    }
}

/// Official field roster in launch order. Hooks and replay may omit, reorder or add result rows.
#[derive(Clone, Debug)]
pub struct FieldSettlement {
    owners: Vec<String>,
    pub result: BattleResult,
}

impl FieldSettlement {
    pub(crate) fn new<'a>(result: BattleResult, owners: impl Iterator<Item = &'a str>) -> Self {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeatScore {
    pub leaks: usize,
    pub boss: f64,
    pub killed: f64,
    pub gain: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settlement_keeps_launch_order_with_missing_and_extra_recorded_rows() {
        let result = FieldSettlement::new(
            json!({"perPlayer":{"q":2,"extra":3}}).into(),
            ["p", "q"].into_iter(),
        );
        assert_eq!(
            result.ordered_seats().collect::<Vec<_>>(),
            [("p", &Value::Null), ("q", &json!(2))]
        );
        assert_eq!(result.result.recording()["perPlayer"]["extra"], 3);
    }

    #[test]
    fn recording_preserves_post_hook_fields_and_scoring_reads_the_requested_seat() {
        let wire = json!({"reason":"cleared","perPlayer":{"q":{"killed":99},"p":{"leaked":[null,{"counted":false},{}],"killed":2,"layerGains":{"b":2,"a":3},"bossDamage":1.25}},"extra":[2,1]});
        let result = BattleResult::from(wire.clone());
        let seat = result.score_for("p").unwrap();
        assert_eq!(
            (seat.leaks, seat.killed, seat.gain, seat.boss),
            (1, 2., 5., 1.25)
        );
        assert!(result.score_for("absent").is_none());
        assert_eq!(wire.to_string(), result.recording().to_string());
    }
}
