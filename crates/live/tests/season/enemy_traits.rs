//! The enemy table of every mode: a row for each enemy a match can bring, in the words of the vocabulary.
use super::{open, port};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Every enemy key a season table names.
fn named_enemies(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::String(s) if s.starts_with("enemy_") => {
            found.insert(s.clone());
        }
        Value::Array(items) => items.iter().for_each(|v| named_enemies(v, found)),
        Value::Object(items) => {
            found.extend(items.keys().filter(|k| k.starts_with("enemy_")).cloned());
            items.values().for_each(|v| named_enemies(v, found));
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn enemy_traits_cover_every_mode_and_use_the_whole_vocabulary() {
    let season = open();
    let mut port = port();
    let mut table = |mode: &str| port.request(&json!({"op": "enemy_traits", "mode": mode})).unwrap();
    let raw = season.modes.get("mode_single_20").unwrap().raw().clone();
    let mut met = BTreeSet::new();
    for name in ["waves", "factions", "choices", "bosses"] {
        assert!(raw[name].is_object(), "{name}");
        named_enemies(&raw[name], &mut met);
    }
    // Other tables' ids can start the same way.
    met.retain(|key| raw["enemies"][key].is_object());
    let mut used = BTreeSet::new();
    let mut digests = BTreeSet::new();
    for mode in raw["config"]["modes"].as_object().unwrap().keys() {
        let table = table(mode);
        digests.insert(table["vocabulary_digest"].as_str().unwrap().to_owned());
        let words = table["vocabulary"]["traits"].as_array().unwrap();
        let mut reached: Vec<String> = met.iter().cloned().collect();
        while let Some(key) = reached.pop() {
            let row = &table["enemies"][&key];
            assert!(row.is_object(), "{mode}: no row for {key}");
            for summoned in row["summons"].as_array().unwrap() {
                let summoned = summoned.as_str().unwrap().to_owned();
                if met.insert(summoned.clone()) {
                    reached.push(summoned);
                }
            }
            for (name, values) in row["traits"].as_object().unwrap() {
                let word = words.iter().find(|w| w["name"] == *name).unwrap_or_else(|| panic!("{key}: {name}"));
                let carried: Vec<_> = word["values"].as_array().unwrap().iter().map(|v| &v["name"]).collect();
                assert_eq!(carried, values.as_object().unwrap().keys().collect::<Vec<_>>(), "{key}: {name}");
                assert!(values.as_object().unwrap().values().all(Value::is_number), "{key}: {name}");
                used.insert(name.clone());
            }
            for (list, field) in [("elements", "elements"), ("immunities", "immune")] {
                let list = table["vocabulary"][list].as_array().unwrap();
                assert!(row[field].as_array().unwrap().iter().all(|v| list.contains(v)), "{key}: {field}");
            }
            for (list, field) in [("ranks", "rank"), ("attacks", "attack"), ("damage", "damage")] {
                assert!(table["vocabulary"][list].as_array().unwrap().contains(&row[field]), "{key}: {field}");
            }
        }
    }
    assert_eq!(digests.len(), 1);
    let table = table("mode_single_20");
    let unused: Vec<_> =
        table["vocabulary"]["traits"].as_array().unwrap().iter().filter(|w| !used.contains(w["name"].as_str().unwrap())).collect();
    assert!(unused.is_empty(), "{unused:?}");
    // What the lion leaves where it wakes a wand.
    let echo = &table["enemies"]["trap_185_vtlntw"];
    assert_eq!((&echo["name"], &echo["hp"], &echo["damage"]), (&json!("黄金回响"), &json!(8000.), &json!("arts")));
    let brings = table["enemies"]["enemy_9032_aclionk"]["summons"].as_array().unwrap();
    assert_eq!(brings.len(), 4);
    assert!(brings.contains(&json!("trap_185_vtlntw")));
}
