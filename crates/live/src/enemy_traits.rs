//! The public facts of every enemy of a mode: its table numbers, and the tags of simcore_enemies::traits for what it
//! does. Nothing here depends on a match.
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use simcore_enemies::{
    GOLDEN_ECHO, REGISTRY, golden_echo_record,
    traits::{self, ELEMENTS, Trait, VOCABULARY},
};
use simcore_model::wave_content::{EnemyDef, EnemyTable, ROUND_EFFECT_EXCLUDED};
use simcore_season::{Season, gamedata::GameData};
use std::collections::BTreeSet;

const RANKS: [&str; 3] = ["NORMAL", "ELITE", "BOSS"];
const ATTACKS: [&str; 4] = ["none", "melee", "ranged", "all"];
const DAMAGE: [&str; 4] = ["none", "phys", "arts", "true"];
/// What an enemy can be immune to (simcore_model::combat::StatusImmunity).
const IMMUNITIES: [&str; 12] = [
    "attract", "levitate", "teleport", "stun", "silence", "freeze", "fear", "tremble", "groundbind", "sleep", "nightmare",
    "palsy",
];

pub fn table(season: &Season, mode: &str) -> Result<Value, String> {
    let gd = season.modes.get(mode)?;
    let table = season.pack.enemies();
    let records = table.records().as_object().ok_or("the season pack has no enemies")?;
    let mut leaders = Map::new();
    let mut enemies = Map::new();
    let bosses = gd.raw()["bosses"].as_object().ok_or("the season has no leaders")?;
    for (id, boss) in bosses {
        let Some(template) = boss["templates"][mode]["template"].as_str() else {
            continue;
        };
        let key = boss["enemyKey"].as_str().ok_or("a leader has no enemy")?;
        let overrides = &gd.wave(template).ok_or("a leader's wave is missing")?["overrides"];
        let mut row = row(table, &gd, key, overrides)?;
        if let Some(pool) = boss["bloodByMode"][mode].as_f64() {
            row["hp"] = json!(pool);
        }
        enemies.insert(key.into(), row);
        let mut changed = Map::new();
        for other in overrides.as_object().into_iter().flat_map(Map::keys).filter(|k| *k != key) {
            changed.insert(other.clone(), self::row(table, &gd, other, overrides)?);
        }
        leaders.insert(
            id.clone(),
            json!({"enemy": key, "hidden": boss["hidden"] == true, "parts": boss["parts"], "changed": changed}),
        );
    }
    for (key, record) in records {
        // An enemy whose hooks the core does not have never takes the field.
        let fielded = record["ability"].is_object() || record["hooks"].as_array().is_none_or(Vec::is_empty);
        if fielded && !enemies.contains_key(key) {
            enemies.insert(key.clone(), row(table, &gd, key, &Value::Null)?);
        }
    }
    // 黄金回响 is a device and has its own record.
    let echo = EnemyTable::new(json!({ GOLDEN_ECHO: golden_echo_record() }));
    enemies.insert(GOLDEN_ECHO.into(), row(&echo, &gd, GOLDEN_ECHO, &Value::Null)?);
    enemies.sort_keys();
    let rounds = gd.mode()["rounds"].as_object().ok_or("the mode has no rounds")?;
    let scale: Map<_, _> = rounds
        .keys()
        .map(|round| Ok((round.clone(), gd.enemy_scale(round.parse().map_err(|_| "a round is not a number")?))))
        .collect::<Result<_, String>>()?;
    let vocabulary = vocabulary();
    let mut data = json!({
        "mode": mode,
        "vocabulary_digest": digest(&vocabulary),
        "vocabulary": vocabulary,
        "round_scale": scale,
        "leaders": leaders,
        "enemies": enemies,
    });
    data["table_digest"] = json!(digest(&json!([data["round_scale"], data["leaders"], data["enemies"]])));
    Ok(data)
}

/// Every closed list a row draws from, in the order a one-hot takes.
fn vocabulary() -> Value {
    let words: Vec<_> = VOCABULARY
        .iter()
        .map(|word| {
            let values: Vec<_> = word.values.iter().map(|(name, unit)| json!({"name": name, "unit": unit})).collect();
            json!({"name": word.name, "meaning": word.meaning, "values": values})
        })
        .collect();
    json!({
        "traits": words, "elements": ELEMENTS, "immunities": IMMUNITIES, "ranks": RANKS, "attacks": ATTACKS,
        "damage": DAMAGE,
    })
}

pub(crate) fn digest(value: &Value) -> String {
    let bytes = serde_json::to_vec(value).expect("a JSON value serializes");
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn row(table: &EnemyTable, gd: &GameData, key: &str, overrides: &Value) -> Result<Value, String> {
    let def = table.enemy(key, overrides, &Value::Null, REGISTRY.read_ability)?;
    let record = &table.records()[key];
    let fielded = traits::fielded(key, &record["ability"], &overrides[key]);
    let attack = fielded.attack.map_or_else(|| record["applyWay"].as_str().unwrap_or("NONE").to_lowercase(), Into::into);
    let tags = tags(&def, record, &overrides[key], attack == "none")?;
    let elements: Vec<_> = ELEMENTS.into_iter().filter(|name| tags.iter().any(|tag| tag.name == *name)).collect();
    let immune: Vec<_> = def.immune.iter().map(|status| format!("{status:?}").to_lowercase()).collect();
    let mut summons = BTreeSet::new();
    mentioned(&record["ability"], table.records(), &mut summons);
    mentioned(&overrides[key]["skills"], table.records(), &mut summons);
    summons.remove(key);
    if record["ability"]["kind"] == "lion" {
        summons.insert(GOLDEN_ECHO.into());
    }
    let mut named = Map::new();
    for tag in tags {
        let word = VOCABULARY.iter().find(|word| word.name == tag.name).expect("a tag is made from its word");
        let values: Map<_, _> = word.values.iter().zip(&tag.values).map(|((name, _), v)| ((*name).into(), json!(v))).collect();
        if named.insert(tag.name.into(), Value::Object(values)).is_some() {
            return Err(format!("{key}: tag {} given twice", tag.name));
        }
    }
    Ok(json!({
        "name": gd.enemy(key).map_or(&record["name"], |enemy| &enemy["name"]),
        "rank": def.rank,
        // Units of the player's side and the treasure, which the season keeps in the enemy table.
        "friendly": ROUND_EFFECT_EXCLUDED.contains(&key),
        "hp": def.max_hp,
        "atk": def.atk,
        "def": def.def,
        "res": def.res,
        "attack_interval": def.bat,
        "attack_speed": def.aspd + fielded.attack_speed,
        "move_speed": def.move_speed,
        "range": fielded.range.unwrap_or(def.range_radius),
        "weight": def.mass_level,
        "block": def.block_cnt,
        "life_cost": def.lpr,
        "element_resistance": def.ep_resistance,
        "element_reduction": def.ep_damage_resistance,
        "counted": !def.not_count_in_total,
        "flying": def.flying,
        "attack": attack,
        "damage": fielded.damage.unwrap_or(def.dmg_type.key()),
        "elements": elements,
        "immune": immune,
        "summons": summons,
        "traits": named,
    }))
}

/// The registered tags, and those the table itself says.
fn tags(def: &EnemyDef, record: &Value, overrides: &Value, no_attack: bool) -> Result<Vec<Trait>, String> {
    let mut tags = traits::traits(&def.key, &record["ability"], overrides)?;
    let mut add = |name: &'static str, values: Vec<f64>| {
        if !tags.iter().any(|tag| tag.name == name) {
            tags.push(Trait { name, values });
        }
    };
    if no_attack {
        add("no_attack", vec![]);
    } else if def.no_air_targets {
        add("ground_only", vec![]);
    }
    if def.taunt_level != 0. {
        add("taunt", vec![def.taunt_level]);
    }
    if def.hp_recovery_per_sec > 0. {
        add("regeneration", vec![def.hp_recovery_per_sec]);
    }
    Ok(tags)
}

/// The enemies an ability's data names: what it splits into, summons or carries as parts.
fn mentioned(value: &Value, records: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::String(key) if records[key.as_str()].is_object() => {
            found.insert(key.clone());
        }
        Value::Array(items) => items.iter().for_each(|item| mentioned(item, records, found)),
        Value::Object(items) => items.values().for_each(|item| mentioned(item, records, found)),
        _ => {}
    }
}
