use crate::{array, gamedata::GameData, num};
use serde_json::{Value, json};

pub fn band_progress_view(
    gd: &GameData,
    band: &str,
    counters: &Value,
    round: i32,
) -> Option<Value> {
    let buff = array(&gd.band(band)?["buffs"])
        .iter()
        .find(|b| b["key"] == "refresh_shop_count_gain_coin_bond_char_chess")?;
    let positive = |key| {
        buff["bbStr"]
            .get(key)
            .or_else(|| buff["bb"].get(key))
            .and_then(Value::as_f64)
            .map(f64::trunc)
            .filter(|n| *n > 0.)
    };
    let count = |key| num(&counters[key], 0.).trunc().max(0.);
    let total = positive("refresh_count")?;
    let mut out =
        json!({"progress":{"current":count("band:chiave:refreshes") % total,"total":total}});
    if let Some(limit) = positive("max_count") {
        let rewards = if counters["band:chiave:r"].as_f64() == Some(f64::from(round)) {
            count("band:chiave")
        } else {
            0.
        };
        out["roundProgress"] = json!({"current":rewards,"total":limit});
    }
    Some(out)
}
