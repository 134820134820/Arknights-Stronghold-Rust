use crate::{array, gamedata::GameData, num};
use serde_json::{Value, json};

pub fn item_progress(gd: &GameData, counters: &Value, item: &Value) -> Option<Value> {
    let rec = gd.item(item["id"].as_str()?)?;
    if !array(&rec["buffs"]).iter().any(|b| {
        matches!(
            b["key"].as_str(),
            Some(
                "sell_char_count_gain_equip_owner_bond"
                    | "sell_char_count_gain_equip_owner_original"
            )
        )
    }) {
        return None;
    }
    let uid = item["uid"]
        .as_str()
        .map_or_else(|| item["uid"].to_string(), str::to_owned);
    Some(
        json!({"current":num(&counters[format!("pack:{uid}")],0.).trunc().max(0.),
       "total":num(&rec["params"]["count"],8.).trunc().max(1.)}),
    )
}

pub fn equipped_item_progress(
    gd: &GameData,
    counters: &Value,
    piece: &Value,
) -> Option<Vec<Value>> {
    let rows: Vec<_> = array(&piece["items"])
        .iter()
        .filter_map(|item| {
            let mut progress = item_progress(gd, counters, item)?;
            if let Some(uid) = item.get("uid") {
                progress["uid"] = uid.clone();
            }
            progress["id"] = item["id"].clone();
            Some(progress)
        })
        .collect();
    (!rows.is_empty()).then_some(rows)
}
