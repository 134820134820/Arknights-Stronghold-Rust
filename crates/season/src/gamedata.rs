use crate::{array, bonds::BondRules, entries, int, num, number, positive_int, truthy};
use serde_json::{Map, Value, json};
use simcore_model::wave_content::{Frame, ROUND_EFFECT_EXCLUDED};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

// Defaults for values the season tables leave out.
const INCOME: [f64; 16] = [
    0., 4., 5., 6., 7., 8., 9., 10., 11., 12., 12., 12., 12., 12., 12., 12.,
];
const CHESS_PRICE: [f64; 6] = [2., 3., 3., 3., 4., 4.];
const POOL_COPIES: [i32; 6] = [12, 14, 18, 16, 8, 5];
/// Stock exceptions by base ID, before co-op scaling. Explicit season limits take priority.
const STOCK_EXCEPTIONS: &[(&str, i32)] = &[
    ("chess_char_6_19_a", 4),
    ("chess_item_3_15_e_a", 5),
    ("chess_item_3_16_e_a", 6),
    ("chess_item_5_05_e_a", 6),
    ("chess_item_5_06_e_a", 5),
    ("chess_item_5_09_e_a", 5),
    ("chess_item_5_11_e_a", 5),
    ("chess_item_5_12_e_a", 5),
    ("chess_item_6_01_e_a", 5),
    ("chess_item_6_07_e_a", 5),
    ("chess_item_6_09_e_a", 5),
];
fn stock_exception(base_id: &str) -> Option<i32> {
    STOCK_EXCEPTIONS.iter().find(|(id, _)| *id == base_id).map(|&(_, n)| n)
}
const UPGRADE_PRICES: [f64; 5] = [5., 8., 11., 12., 13.];
const SHOP_CHESS_SLOTS: [i32; 6] = [3, 4, 4, 5, 5, 5];
// The limits listed by the season tables are seconds of the on-screen countdown. The battle under it advances
// faster: two battle seconds per countdown second in ordinary and joint battles, one and a half in leader rounds.
// Spawn times, attack intervals and deployment points all count battle seconds.
pub const COMBAT_TIME_SCALE: f64 = 2.;
pub const LEADER_TIME_SCALE: f64 = 1.5;

// Count five seconds of the leader countdown before field time begins.
const LEADER_ENTRY_SECONDS: f64 = 5.;

/// Rounds with their own countdown: (round, seconds in the season tables, countdown seconds).
const ROUND_CLOCKS: [(i32, f64, f64); 1] = [(7, 85., 70.)];
/// Countdown of the co-op joint battle: (from round, seconds).
const UNITE_CLOCKS: [(i32, f64); 3] = [(1, 40.), (3, 60.), (6, 80.)];

/// The countdown of round `r`, whose table lists `listed` seconds.
fn round_clock(r: i32, listed: f64) -> f64 {
    ROUND_CLOCKS
        .iter()
        .find(|(round, table, _)| *round == r && *table == listed)
        .map_or(listed, |(_, _, shown)| *shown)
}

#[cfg(test)]
const HARD: &str = "mode_multi_hard";
#[cfg(test)]
const ABYSS: &str = "mode_multi_abyss";

/// Round effects of the solo levels with a fixed schedule: the effects each round adds, from round 1,
/// as the suffix of `aceffect_enemy_*`. Effects accumulate across rounds. Their values and exclusion
/// lists come from the season's effects.json.
const SOLO_SERVER_SCHEDULES: &[(i32, &[&[&str]])] = &[
    (15, &[&["31"], &["7"], &[], &["7"], &["2"], &["2"], &["24"], &["11"], &["32"], &["2"], &["7"], &["7"], &["7"], &["18"], &["2"]]),
    (16, &[&["23"], &["7"], &[], &["7"], &["2"], &["19"], &["2"], &["11"], &["11"], &["19"], &["7"], &["11"], &["27"], &["18"], &["2"]]),
    (17, &[&["33"], &["7"], &[], &["7"], &["2_5"], &["19"], &["2_3"], &["30"], &["11"], &["39"], &["7"], &["11"], &["27"], &["35"], &["2"]]),
    (18, &[&["36"], &["7"], &[], &["7"], &["2_3"], &["19"], &["11"], &["28"], &["16"], &["21"], &["7"], &["11"], &["21"], &["35"], &["2"]]),
    (19, &[&["7"], &["7"], &[], &["7"], &["2_5"], &["19"], &["2"], &["30"], &["16"], &["7"], &["7"], &["2_3"], &["21"], &["21"], &["2"]]),
    (20, &[&["7"], &["7"], &[], &["7"], &["2_3"], &["7"], &["11"], &[], &["16"], &["38"], &["7"], &["2_3"], &["27"], &["27"], &["2"]]),
];

/// The enemyScale rows a schedule gives, one per round, from the season's effects.json.
///
/// Every `enemy_attribute_mul` buff multiplies `max_hp` and `atk` for the enemies outside its own
/// `enemy_exclude`. The rows carry exactly two exclusion lists: `ROUND_EFFECT_EXCLUDED` stays outside
/// `hp` and `atk` (wave_content::round_effects_exclude), and that list plus the supply-exempt devices
/// stays outside `supplyHp` as well, because those devices' kits divide their health by it (hit_count,
/// helm_shell, echo). So `hp` and `atk` multiply every buff, `supplyHp` multiplies the `max_hp` of the
/// buffs that also exclude devices, and a device ends at `hp / supplyHp`. A buff these fields cannot
/// carry exactly (another list, another stat, an attack bonus that skips devices, an effect that
/// expires) is an error.
fn solo_scale_rows(raw: &Value, rounds: &[&[&str]]) -> Result<Map<String, Value>, String> {
    let round_excluded: BTreeSet<&str> = ROUND_EFFECT_EXCLUDED.into_iter().collect();
    let mut supply_exempt: Option<BTreeSet<&str>> = None;
    let mut exclude_effect: Option<String> = None;
    let (mut hp, mut atk, mut supply) = (1f64, 1f64, 1f64);
    let (mut k_hp, mut k_atk) = (0u32, 0u32);
    let mut rows = Map::new();
    for (i, added) in rounds.iter().enumerate() {
        for suffix in *added {
            let id = format!("aceffect_enemy_{suffix}");
            let effect = &raw["effects"][&id];
            if !effect.is_object() {
                return Err(format!("{id} is not in effects.json"));
            }
            if effect["effectType"] != "ENEMY" || effect["counterType"] != "NONE" {
                return Err(format!(
                    "{id}: effectType {} counterType {}",
                    effect["effectType"], effect["counterType"]
                ));
            }
            if effect["continuedRound"].as_f64() != Some(-1.) {
                return Err(format!("{id} lasts {} rounds", effect["continuedRound"]));
            }
            let buffs = array(&effect["buffs"]);
            if buffs.is_empty() {
                return Err(format!("{id} has no buffs"));
            }
            for buff in buffs {
                if buff["key"] != "enemy_attribute_mul" || buff["countType"] != "NONE" {
                    return Err(format!(
                        "{id}: buff {} countType {}",
                        buff["key"], buff["countType"]
                    ));
                }
                let bb = buff["bb"]
                    .as_object()
                    .ok_or_else(|| format!("{id}: buff without bb"))?;
                if let Some(other) = bb.keys().find(|k| !matches!(k.as_str(), "max_hp" | "atk")) {
                    return Err(format!("{id}: no enemyScale field carries {other}"));
                }
                let excluded: BTreeSet<&str> = buff["bbStr"]["enemy_exclude"]
                    .as_str()
                    .unwrap_or("")
                    .split('|')
                    .filter(|key| !key.is_empty())
                    .collect();
                if !excluded.is_superset(&round_excluded) {
                    return Err(format!("{id}: enemy_exclude lacks a round-excluded enemy"));
                }
                let devices: BTreeSet<&str> =
                    excluded.difference(&round_excluded).copied().collect();
                let factor = |key: &str| -> Result<Option<f64>, String> {
                    bb.get(key)
                        .map(|v| {
                            v.as_f64()
                                .filter(|x| x.is_finite() && *x > 0.)
                                .ok_or_else(|| format!("{id}: {key} {v}"))
                        })
                        .transpose()
                };
                if let Some(f) = factor("atk")? {
                    if !devices.is_empty() {
                        return Err(format!("{id}: an attack bonus that skips devices"));
                    }
                    atk *= f;
                    k_atk += 1;
                }
                if let Some(f) = factor("max_hp")? {
                    hp *= f;
                    k_hp += 1;
                    if !devices.is_empty() {
                        if supply_exempt.as_ref().is_some_and(|seen| *seen != devices) {
                            return Err(format!("{id}: a second supply exclusion list"));
                        }
                        supply_exempt = Some(devices);
                        supply *= f;
                    }
                }
                if excluded == round_excluded && exclude_effect.is_none() {
                    exclude_effect = Some(id.clone());
                }
            }
        }
        let mut row =
            json!({"hp": hp, "atk": atk, "speed": 1, "kHp": k_hp, "kAtk": k_atk, "aspdAdd": 0});
        if supply != 1. {
            row["supplyHp"] = json!(supply);
        }
        if let Some(id) = &exclude_effect {
            row["excludeEffect"] = json!(id);
        }
        rows.insert((i + 1).to_string(), row);
    }
    Ok(rows)
}

/// The enemyScale of a solo level with a schedule. Every other mode keeps its table.
fn scheduled_solo_scale(raw: &Value, mode_id: &str) -> Result<Option<Value>, String> {
    let level = mode_id
        .strip_prefix("mode_single_")
        .and_then(|s| s.parse::<i32>().ok());
    let Some((level, rounds)) = SOLO_SERVER_SCHEDULES
        .iter()
        .find(|(l, _)| Some(*l) == level)
    else {
        return Ok(None);
    };
    let Some(mode_es) = raw["config"]["modes"][mode_id]["enemyScale"].as_object() else {
        return Ok(None); // Synthetic fixtures may only describe a clock.
    };
    let rows = solo_scale_rows(raw, rounds)
        .map_err(|error| format!("solo level {level} schedule: {error}"))?;
    let mut out = Map::new();
    for round in mode_es.keys() {
        let row = rows
            .get(round)
            .ok_or_else(|| format!("solo level {level} schedule has no round {round}"))?;
        out.insert(round.clone(), row.clone());
    }
    Ok(Some(Value::Object(out)))
}

fn own<'a>(map: &'a Value, id: &str) -> Option<&'a Value> {
    if id.is_empty() {
        return None;
    }
    map.get(id).filter(|rec| rec.is_object() || rec.is_array())
}

pub fn item_key(id: &str) -> &str {
    id.strip_suffix("_a")
        .or_else(|| id.strip_suffix("_b"))
        .unwrap_or(id)
}

fn nonnegative(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| *n >= 0.)
}
fn positive(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| *n > 0.)
}

fn tier_default<T: Copy>(items: &[T], tier: i32, fallback: T) -> T {
    items
        .get((i64::from(tier) - 1) as usize)
        .copied()
        .unwrap_or(fallback)
}

// Objects merge; scalars and arrays replace.
fn merge_data(base: &mut Value, changes: &Value) {
    match (base.as_object_mut(), changes.as_object()) {
        (Some(base), Some(changes)) => {
            for (k, v) in changes {
                merge_data(base.entry(k).or_insert(Value::Null), v);
            }
        }
        _ => *base = changes.clone(),
    }
}

fn is_shop_item(item: &Value) -> bool {
    item["itemType"] == "EQUIP"
        && int(&item["tier"]).is_some()
        && ["isGolden", "hideInShop", "shopExcluded"]
            .iter()
            .all(|key| !truthy(&item[*key]))
}

pub fn boss_pool_share_of(mode: &Value, config: &Value, solo: bool, alive: Option<f64>) -> f64 {
    let pick = |key, d| {
        positive(&mode[key])
            .or_else(|| positive(&config[key]))
            .unwrap_or(d)
    };
    let flag = |key, d| {
        mode[key]
            .as_bool()
            .or_else(|| config[key].as_bool())
            .unwrap_or(d)
    };
    if solo {
        return pick("solo", 1.);
    }
    let full = pick("aliveFull", 4.).floor().max(1.);
    let alive = alive
        .filter(|n| n.is_finite() && *n >= 1.)
        .map_or(full, |n| n.floor().min(full));
    if flag("perPlayer", true) {
        return pick("coop", 1.) * alive;
    }
    pick("coop", 1.)
        * if flag("aliveScaling", false) {
            alive / full
        } else {
            1.
        }
}

// Most slots one reward offer can have.
pub const MAX_OFFER_SLOTS: i32 = 6;

pub struct SeasonTables {
    raw: Arc<Value>,
    pub visible_chess: Vec<String>,
    pub shop_items_by_tier: BTreeMap<i32, Vec<String>>,
    pub bond_ids: Vec<String>,
    fixed_gift_items: BTreeSet<String>,
    fusions: BTreeMap<String, [String; 2]>,
    commands: BTreeMap<String, (String, usize)>,
}

impl SeasonTables {
    fn new(raw: Arc<Value>) -> Self {
        let mut visible_chess: Vec<_> = entries(&raw["chess"])
            .filter(|(_, c)| {
                truthy(&c["visible"])
                    && ["isGolden", "isDiy", "isHidden"]
                        .iter()
                        .all(|key| !truthy(&c[*key]))
                    && int(&c["tier"]).is_some()
            })
            .map(|(id, _)| id.clone())
            .collect();
        visible_chess.sort();
        let mut shop_items_by_tier: BTreeMap<i32, Vec<String>> = BTreeMap::new();
        for (id, item) in entries(&raw["items"]).filter(|(_, item)| is_shop_item(item)) {
            shop_items_by_tier
                .entry(int(&item["tier"]).unwrap())
                .or_default()
                .push(id.clone());
        }
        for items in shop_items_by_tier.values_mut() {
            items.sort();
        }
        let mut bond_ids: Vec<_> = entries(&raw["bonds"]).map(|(id, _)| id.clone()).collect();
        bond_ids.sort_by(|a, b| {
            num(&raw["bonds"][a]["identifier"], 99.)
                .total_cmp(&num(&raw["bonds"][b]["identifier"], 99.))
                .then(a.cmp(b))
        });
        let fixed_gift_items = entries(&raw["garrisons"])
            .filter(|(_, g)| g["effectKey"] == "SERVER_GAIN_EQUIP")
            .filter_map(|(_, g)| g["bbStr"]["chess"].as_str())
            .filter(|id| own(&raw["items"], id).is_some())
            .map(str::to_owned)
            .collect();
        let fusions = entries(&raw["items"])
            .filter(|(_, item)| item["canFuse"] == true)
            .filter_map(|(id, item)| {
                Some((item["fuseResult"].as_str()?.to_owned(), [id.clone(), item["fuseWith"].as_str()?.to_owned()]))
            })
            .collect();
        // Preserve the first matching row in season order, including shared skill ids.
        let mut commands = BTreeMap::new();
        for (band, row) in entries(&raw["bands"]) {
            for (index, skill) in array(&row["skills"]).iter().enumerate() {
                if let Some(id) = skill["effectId"].as_str() {
                    commands
                        .entry(id.to_owned())
                        .or_insert_with(|| (band.clone(), index));
                }
            }
        }
        Self {
            commands,
            raw,
            visible_chess,
            shop_items_by_tier,
            bond_ids,
            fixed_gift_items,
            fusions,
        }
    }
}

pub struct GameData {
    tables: Arc<SeasonTables>,
    config: Value,
    empty_object: Value,
    mode_id: String,
    scheduled_enemies: Option<Value>,
    pub bond_rules: BondRules,
    pub mode_inactive_bonds: BTreeSet<String>,
    pub inactive_enemies: BTreeSet<String>,
    /// The pieces of the shared pool in this mode, by id.
    pub stock: Vec<StockPiece>,
}

/// A piece the shared pool can hold.
pub struct StockPiece {
    pub id: String,
    pub copies: i32,
    pub tier: i32,
    /// `GameData::deciding_bonds`.
    pub bonds: Vec<String>,
}

impl std::ops::Deref for GameData {
    type Target = SeasonTables;
    fn deref(&self) -> &SeasonTables {
        &self.tables
    }
}

/// A season owns its lazy, immutable mode views.
pub struct Modes {
    tables: Arc<SeasonTables>,
    views: BTreeMap<String, std::sync::OnceLock<Result<Arc<GameData>, String>>>,
}

impl Modes {
    pub(super) fn raw(&self) -> &Arc<Value> {
        &self.tables.raw
    }
    /// Direct construction for in-memory game-rule fixtures.
    pub fn new(raw: Arc<Value>) -> Self {
        let views = entries(&raw["config"]["modes"])
            .map(|(id, _)| (id.clone(), Default::default()))
            .collect();
        Self {
            views,
            tables: Arc::new(SeasonTables::new(raw)),
        }
    }
    pub fn get(&self, id: &str) -> Result<Arc<GameData>, String> {
        self.views
            .get(id)
            .ok_or_else(|| format!("unknown mode {id:?}"))?
            .get_or_init(|| GameData::from_tables(self.tables.clone(), id).map(Arc::new))
            .clone()
    }
}

impl GameData {
    /// In-memory fixture constructor. Use Season::open and modes.get for external data.
    pub fn new(raw: Arc<Value>, mode_id: &str) -> Self {
        Self::from_tables(Arc::new(SeasonTables::new(raw)), mode_id)
            .expect("invalid in-memory game fixture")
    }
    fn from_tables(tables: Arc<SeasonTables>, mode_id: &str) -> Result<Self, String> {
        let raw = &tables.raw;
        let mut config = raw
            .get("config")
            .filter(|v| v.is_object() || v.is_array())
            .cloned()
            .unwrap_or_else(|| json!({}));
        let mode = own(&raw["config"]["modes"], mode_id).unwrap_or(&Value::Null);
        if let Some(fields) = config.as_object_mut() {
            for (key, base) in fields {
                if key != "modes"
                    && let Some(change) = mode.get(key)
                {
                    merge_data(base, change);
                }
            }
        }
        let strings = |key| {
            array(&mode[key])
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        let mode_inactive_bonds = strings("inactiveBondIds");
        let bond_rules = BondRules::new(&raw["bonds"], &tables.bond_ids, &mode_inactive_bonds);
        let inactive_enemies = strings("inactiveEnemyKeys");
        let scheduled_enemies = scheduled_solo_scale(raw, mode_id)?;
        let mut data = Self {
            tables,
            config,
            empty_object: json!({}),
            mode_id: mode_id.into(),
            scheduled_enemies,
            bond_rules,
            mode_inactive_bonds,
            inactive_enemies,
            stock: Vec::new(),
        };
        data.stock = data
            .visible_chess
            .iter()
            .map(|id| StockPiece {
                id: id.clone(),
                copies: data.pool_copies(id),
                tier: data.tier_of(id),
                bonds: data
                    .deciding_bonds(data.chess(id).unwrap_or(&Value::Null))
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            })
            .collect();
        Ok(data)
    }

    pub fn raw(&self) -> &Value {
        &self.raw
    }
    pub fn config(&self) -> &Value {
        &self.config
    }
    pub fn mode(&self) -> &Value {
        own(&self.raw["config"]["modes"], &self.mode_id).unwrap_or(&self.empty_object)
    }
    pub fn mode_id(&self) -> &str {
        &self.mode_id
    }
    pub fn economy(&self) -> &Value {
        &self.config["economy"]
    }
    pub fn chess(&self, id: &str) -> Option<&Value> {
        own(&self.raw["chess"], id)
    }
    pub fn items(&self) -> impl Iterator<Item = (&String, &Value)> {
        entries(&self.raw["items"])
    }
    pub fn item(&self, id: &str) -> Option<&Value> {
        own(&self.raw["items"], id)
    }
    pub fn bond(&self, id: &str) -> Option<&Value> {
        own(&self.raw["bonds"], id)
    }
    /// A bond without layers (调和, 协防干员, 独行, 绝技).
    pub fn no_stack(&self, id: &str) -> bool {
        self.bond(id).is_some_and(|r| r["noStack"] == true)
    }
    pub fn command_skill(&self, id: &str) -> Option<&Value> {
        let (_, index) = self.commands.get(id)?;
        Some(&self.command_band(id)?["skills"][*index])
    }
    /// The first strategy with the command `id`.
    pub fn command_band(&self, id: &str) -> Option<&Value> {
        let (band, _) = self.commands.get(id)?;
        Some(&self.raw["bands"][band])
    }
    pub fn band(&self, id: &str) -> Option<&Value> {
        own(&self.raw["bands"], id)
    }
    pub fn garrison(&self, id: &str) -> Option<&Value> {
        own(&self.raw["garrisons"], id)
    }
    pub fn effect(&self, id: &str) -> Option<&Value> {
        own(&self.raw["effects"], id)
    }
    pub fn enemy(&self, id: &str) -> Option<&Value> {
        own(&self.raw["enemies"], id)
    }
    pub fn wave(&self, id: &str) -> Option<&Value> {
        own(&self.raw["waves"], id)
    }
    pub fn stage(&self, id: &str) -> Option<&Value> {
        own(&self.raw["stages"], id)
    }
    pub fn boss(&self, id: &str) -> Option<&Value> {
        own(&self.raw["bosses"], id)
    }
    pub fn token(&self, id: &str) -> Option<&Value> {
        own(&self.raw["tokens"], id)
    }
    pub fn choices(&self) -> &Value {
        own(&self.raw, "choices").unwrap_or(&self.empty_object)
    }
    pub fn factions(&self) -> &Value {
        own(&self.raw, "factions").unwrap_or(&self.empty_object)
    }

    pub fn boss_pool_hp(&self, id: &str, alive: Option<f64>) -> f64 {
        let base = self.boss_base_hp(id);
        ((base * self.boss_pool_share(alive) + 0.5).floor()).max(1.)
    }
    fn boss_base_hp(&self, id: &str) -> f64 {
        let boss = self.boss(id).unwrap_or(&Value::Null);
        boss["bloodByMode"][&self.mode_id]
            .as_f64()
            .or_else(|| boss["bloodPoint"][self.difficulty().as_ref()].as_f64())
            .or_else(|| entries(&boss["bloodPoint"]).find_map(|(_, value)| value.as_f64()))
            .unwrap_or(500_000.)
    }
    pub fn boss_pool_share(&self, alive: Option<f64>) -> f64 {
        boss_pool_share_of(
            &self.mode()["bossHpScale"],
            &self.config["bossHpScale"],
            self.is_solo(),
            alive,
        )
    }

    pub fn titles(&self) -> Vec<Value> {
        array(&self.config["titles"])
            .iter()
            .map(|t| {
                let mut t = t.clone();
                if let Some(id) = t["id"].as_str() {
                    let override_ = &self.raw["tuning"]["titles"][id];
                    if override_["stat"].is_string() {
                        t["stat"] = override_["stat"].clone();
                    }
                    if matches!(override_["rule"].as_str(), Some("min" | "max")) {
                        t["rule"] = override_["rule"].clone();
                    }
                }
                t
            })
            .collect()
    }

    pub fn stand_in(&self, id: &str) -> Option<Value> {
        // The backup body at this chess's training status.
        let chess = self.chess(id)?;
        let backup = &chess["backup"];
        let char_id = backup["charId"].as_str().filter(|id| !id.is_empty())?;
        if chess["chessType"] != "NORMAL" || chess["charId"] == char_id {
            return None;
        }
        let unit = own(&self.raw["backups"]["units"], char_id)?;
        let form = own(&unit["forms"], &status_key(&chess["status"]))?;
        let mut record = compose_unit_record(chess, backup, unit, form);
        record["standInFor"] = chess["charId"].clone();
        Some(record)
    }

    pub fn base_id_of<'a>(&'a self, id: &'a str) -> Cow<'a, str> {
        let rec = self.chess(id);
        if let Some(base) = rec
            .and_then(|c| c["baseId"].as_str())
            .filter(|s| !s.is_empty())
        {
            return base.into();
        }
        if rec.is_none_or(|c| truthy(&c["isGolden"]))
            && let Some(stem) = id.strip_suffix("_b")
        {
            return format!("{stem}_a").into();
        }
        id.into()
    }
    pub fn golden_id_of<'a>(&'a self, id: &'a str) -> Option<Cow<'a, str>> {
        if let Some(alt) = self
            .chess(&self.base_id_of(id))
            .and_then(|c| c["goldenId"].as_str())
            .filter(|id| self.chess(id).is_some())
        {
            return Some(alt.into());
        }
        let alt = id
            .strip_suffix("_a")
            .map_or_else(|| Cow::Borrowed(id), |stem| Cow::Owned(format!("{stem}_b")));
        self.chess(&alt).map(|_| alt)
    }
    pub fn is_golden(&self, id: &str) -> bool {
        self.chess(id)
            .or_else(|| self.item(id))
            .is_some_and(|r| truthy(&r["isGolden"]))
    }
    pub fn tier_of(&self, id: &str) -> i32 {
        self.chess(id)
            .or_else(|| self.item(id))
            .and_then(|r| int(&r["tier"]))
            .unwrap_or(1)
    }
    pub fn income(&self, round: i32) -> f64 {
        let arr = &self.economy()["income"];
        let v = if arr.is_array() {
            nonnegative(&arr[round as usize])
        } else {
            INCOME.get(round as usize).copied()
        };
        v.unwrap_or_else(|| {
            num(&self.economy()["incomeCap"], 12.)
                .min(3. + f64::from(round))
                .max(0.)
        })
    }
    pub fn chess_price(&self, id: &str) -> f64 {
        let rec = self.chess(id).unwrap_or(&Value::Null);
        let tier = self.tier_of(id);
        let key = tier.to_string();
        let form = if truthy(&rec["isGolden"]) {
            "golden"
        } else {
            "normal"
        };
        nonnegative(&self.mode()["economy"]["chessPrice"][&key][form])
            .or_else(|| nonnegative(&rec["price"]))
            .unwrap_or_else(|| {
                num(
                    &self.economy()["chessPrice"][&key][form],
                    tier_default(&CHESS_PRICE, tier, 3.),
                )
            })
    }
    pub fn sell_price(&self, id: &str) -> f64 {
        let rec = self.chess(id).unwrap_or(&Value::Null);
        let key = self.tier_of(id).to_string();
        let form = if truthy(&rec["isGolden"]) {
            "golden"
        } else {
            "normal"
        };
        nonnegative(&self.mode()["economy"]["chessSell"][&key][form])
            .or_else(|| nonnegative(&rec["sellPrice"]))
            .unwrap_or_else(|| num(&self.economy()["chessSell"][&key][form], 1.))
    }
    pub fn item_price(&self, id: &str) -> f64 {
        self.item(id)
            .and_then(|r| nonnegative(&r["price"]))
            .unwrap_or(2.)
    }
    pub fn refresh_price(&self) -> f64 {
        num(&self.economy()["refreshPrice"], 1.).max(0.)
    }
    pub fn deploy_cap(&self) -> i32 {
        positive_int(&self.economy()["deployCap"], 8)
    }
    pub fn equip_per_chess(&self) -> i32 {
        positive_int(&self.economy()["equipPerChess"], 2)
    }
    pub fn equip_slots(&self, id: &str) -> i32 {
        positive_int(
            &self.chess(id).unwrap_or(&Value::Null)["equipSlotNum"],
            self.equip_per_chess(),
        )
    }
    pub fn copies_in(&self, id: &str) -> i32 {
        if self.is_golden(id) { self.golden_copies() } else { 1 }
    }
    pub fn golden_copies(&self) -> i32 {
        positive_int(&self.economy()["goldenCopies"], 3)
    }
    pub fn item_merge_count(&self) -> i32 {
        positive_int(&self.economy()["itemMergeCount"], 2)
    }
    pub fn leftover_kept_bands(&self) -> Vec<&str> {
        if truthy(&self.raw["config"]["version"]) {
            return entries(&self.raw["bands"])
                .filter(|(_, b)| {
                    array(&b["buffs"])
                        .iter()
                        .any(|buff| buff["key"] == "coin_carry_over")
                })
                .filter_map(|(_, b)| b["bandId"].as_str())
                .collect();
        }
        let ids = &self.economy()["leftoverFundsKeptByBands"];
        let mut out: Vec<_> = if ids.is_array() {
            array(ids).iter().filter_map(Value::as_str).collect()
        } else {
            vec!["band_cannot"]
        };
        let extra: Vec<_> = entries(&self.raw["bands"])
            .filter(|(_, b)| b["effectRef"].as_str().is_some_and(|id| out.contains(&id)))
            .filter_map(|(_, b)| b["bandId"].as_str())
            .collect();
        out.extend(extra);
        out
    }
    pub fn default_band_id(&self) -> &str {
        let configured = self.economy()["defaultBandId"]
            .as_str()
            .unwrap_or("band_bldsk");
        // The default the tables name is not offered this season: a seat that never picks gets band_amiya.
        if configured == "band_bldsk"
            && self.band(configured).is_none()
            && self.band_allowed("band_amiya")
        {
            return "band_amiya";
        }
        configured
    }
    pub fn default_start_lp(&self) -> i32 {
        let economy = self.economy();
        let configured = positive_int(&economy["defaultStartLp"], 28);
        let id = self.default_band_id();
        if id != economy["defaultBandId"].as_str().unwrap_or("band_bldsk") {
            return self
                .band(id)
                .map_or(configured, |b| positive_int(&b["totalHp"], configured));
        }
        configured
    }
    pub fn reward_offer(&self) -> Value {
        let cfg = &self.economy()["rewardOffer"];
        json!({"count":positive_int(&cfg["count"],3).min(MAX_OFFER_SLOTS),
            "tierOffset":int(&cfg["tierOffset"]).unwrap_or(1), "maxTier":positive_int(&cfg["maxTier"],6),
            "price":num(&cfg["price"],0.).max(0.)})
    }
    pub fn pool_copies(&self, base_id: &str) -> i32 {
        let tier = self.tier_of(base_id);
        let nonneg = |value| int(value).filter(|n| *n >= 0);
        let base = nonneg(&self.economy()["poolCopiesOverrides"][base_id])
            .or_else(|| stock_exception(base_id))
            .or_else(|| nonneg(&self.economy()["poolCopies"][tier.to_string()]))
            .unwrap_or_else(|| tier_default(&POOL_COPIES, tier, 10));
        base * if self.is_solo() {
            1
        } else {
            positive_int(&self.economy()["coopPoolMultiplier"], 1)
        }
    }
    pub fn item_pool_copies(&self, id: &str) -> Option<i32> {
        let base = self.base_id_of(id);
        let rec = self.item(&base).filter(|r| is_shop_item(r))?;
        let e = self.economy();
        let ov = &e["itemPoolCopiesOverrides"][base.as_ref()];
        let count = if !ov.is_null() {
            int(ov)
        } else if let Some(count) = stock_exception(&base) {
            Some(count)
        } else {
            int(&e["itemPoolCopies"][int(&rec["tier"])?.to_string()])
        };
        count.filter(|n| *n >= 0)
    }
    pub fn fused_from(&self, id: &str) -> Option<&[String; 2]> {
        self.fusions.get(id)
    }
    pub fn is_unlimited_gift_item(&self, id: &str) -> bool {
        self.fixed_gift_items.contains(self.base_id_of(id).as_ref())
    }
    pub fn merge_count(&self, id: &str) -> i32 {
        let Some(c) = self.chess(id).filter(|c| !truthy(&c["isGolden"])) else {
            return 0;
        };
        int(&c["upgradeNum"])
            .filter(|n| *n > 0)
            .or_else(|| int(&self.economy()["mergeCountOverrides"][id]))
            .unwrap_or_else(|| positive_int(&self.economy()["mergeCount"], 3))
    }

    pub fn is_solo(&self) -> bool {
        self.mode()["type"] == "SINGLE" || self.mode_id.starts_with("mode_single_")
    }
    pub fn difficulty(&self) -> Cow<'_, str> {
        self.mode()["difficulty"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(Cow::Borrowed)
            .unwrap_or_else(|| {
                if self.mode_id.is_empty() {
                    "NORMAL".into()
                } else {
                    self.mode_id
                        .rsplit('_')
                        .next()
                        .unwrap()
                        .to_uppercase()
                        .into()
                }
            })
    }
    pub fn last_round(&self) -> i32 {
        positive_int(
            &self.mode()["lastRound"],
            if self.mode_id == "mode_single_funny" {
                9
            } else {
                14
            },
        )
    }
    pub fn boss_round(&self) -> i32 {
        positive_int(&self.mode()["bossRound"], self.last_round())
    }
    pub fn hidden_round(&self) -> Option<i32> {
        int(&self.mode()["hiddenRound"]).filter(|n| *n > 0)
    }
    /// The boss round and the hidden round, where the seats of a team share fields and one life pool.
    pub fn is_leader_round(&self, round: i32) -> bool {
        round == self.boss_round() || self.hidden_round() == Some(round)
    }
    pub fn max_shop_level(&self) -> i32 {
        positive_int(&self.mode()["maxShopLevel"], 6)
    }
    pub fn round_cfg(&self, r: i32) -> Option<&Value> {
        own(&self.mode()["rounds"], &r.to_string())
    }
    pub fn sp_rounds(&self) -> Vec<i32> {
        array(&self.mode()["spRounds"])
            .iter()
            .filter_map(int)
            .collect()
    }
    pub fn upgrade_prices(&self) -> Vec<f64> {
        self.mode()["upgradePrices"].as_array().map_or_else(
            || UPGRADE_PRICES.to_vec(),
            |a| a.iter().map(|v| num(v, 99.).max(0.)).collect(),
        )
    }
    pub fn upgrade_base(&self, level: i32) -> Option<f64> {
        (level < self.max_shop_level()).then(|| tier_default(&self.upgrade_prices(), level, 99.))
    }
    pub fn shop_slots(&self, level: i32) -> Value {
        let s = &self.mode()["shopSlots"][level.to_string()];
        let chess = int(&s["chess"])
            .filter(|n| *n >= 0)
            .unwrap_or_else(|| tier_default(&SHOP_CHESS_SLOTS, level, 5));
        let item = int(&s["item"]).filter(|n| *n >= 0).unwrap_or(1);
        json!({"chess":chess.min(8), "item":item.min(4)})
    }
    /// The countdown shown for round `r`, in its own seconds.
    pub fn combat_time_limit_real(&self, r: i32) -> f64 {
        let listed = self
            .round_cfg(r)
            .and_then(|rc| positive(&rc["combatTimeLimit"]))
            .or_else(|| positive(&self.mode()["combatTimeLimit"][r.to_string()]))
            .unwrap_or(60.);
        round_clock(r, listed)
    }
    /// Round `r`'s limit in the fight's own seconds.
    pub fn combat_time_limit(&self, r: i32) -> f64 {
        self.combat_time_limit_real(r) * self.combat_time_scale()
    }
    pub fn combat_time_scale(&self) -> f64 {
        COMBAT_TIME_SCALE
    }
    pub fn leader_time_scale(&self) -> f64 {
        LEADER_TIME_SCALE
    }
    /// The joint battle's limit in round `r`, in battle seconds.
    pub fn unite_time_limit(&self, r: i32) -> f64 {
        let clock = UNITE_CLOCKS
            .iter()
            .rev()
            .find(|(from, _)| r >= *from)
            .map_or(UNITE_CLOCKS[0].1, |(_, seconds)| *seconds);
        clock * self.combat_time_scale()
    }
    pub fn boss_level_time(&self, r: i32) -> Option<f64> {
        self.round_cfg(r)
            .and_then(|rc| positive(&rc["levelMaxPlayTime"]))
    }
    /// Seconds until life starts draining, before `leader_time_scale`. In solo leader rounds the time
    /// spent entering the round is subtracted from the level limit. Without a level limit, the season's
    /// `bossOvertimeAfter` applies.
    pub fn boss_overtime_start(&self, r: i32) -> f64 {
        match self.boss_level_time(r) {
            Some(limit)
                if self.round_cfg(r).is_some_and(|cfg| cfg["isBoss"] == true)
                    && self.config["version"]["id"] == crate::Season::VERSION =>
            {
                (limit - LEADER_ENTRY_SECONDS).max(0.)
            }
            Some(limit) => limit,
            None => self.boss_overtime_after_real(),
        }
    }
    pub fn enemy_scale(&self, r: i32) -> Value {
        let scales = self
            .scheduled_enemies
            .as_ref()
            .unwrap_or_else(|| &self.mode()["enemyScale"]);
        let e = &scales[r.to_string()];
        let speed = num(&e["speed"], 1.).max(0.01);
        let mut scale = json!({"hpMul":num(&e["hp"],1.).max(0.01),"atkMul":num(&e["atk"],1.).max(0.),"speedMul":speed});
        if num(&e["aspdAdd"], 0.) != 0. {
            scale["aspdAdd"] = e["aspdAdd"].clone();
        }
        let supply = num(&e["supplyHp"], 1.);
        if supply > 0. && supply != 1. {
            scale["supplyHpMul"] = json!(supply);
        }
        scale
    }
    pub fn timer(&self, key: &str) -> f64 {
        positive(&self.config["timers"][key]).unwrap_or(match key {
            "infoCheck" => 25.,
            "bandDraft" => 50.,
            "bandTurn" | "spFirst" => 30.,
            "battleCheck" => 3.,
            "spTurn" => 16.,
            _ => 10.,
        })
    }
    pub fn lp_cap_per_round(&self) -> i32 {
        positive_int(&self.config["lpCapPerRound"], 10)
    }
    pub fn boss_overtime_after_real(&self) -> f64 {
        num(&self.config["bossOvertimeAfter"], 150.).max(0.)
    }
    pub fn boss_overtime_drain_real(&self) -> f64 {
        num(&self.config["bossOvertimeDrainPerSec"], 1.).max(0.)
    }
    pub fn boss_overtime_due(&self, gt: f64, after_real: Option<f64>) -> f64 {
        let over = gt / self.leader_time_scale()
            - after_real.unwrap_or_else(|| self.boss_overtime_after_real());
        if over >= 1. {
            over.floor() * self.boss_overtime_drain_real()
        } else {
            0.
        }
    }
    /// The round's own field (ordinary, leader or hidden), on its battle's frame.
    pub fn fight_flags(&self, round: i32, frame: Frame) -> Value {
        let mut flags = self.dp();
        let window = 2.0 + 0.1 * f64::from(round.max(0));
        let lead_in = window + frame.seconds + 0.5;
        flags["leadIn"] = json!(lead_in);
        flags["startOpCooldown"] = json!(lead_in + 0.2);
        flags
    }
    /// Joint defence starts the schedule half a second after the last deployment.
    pub fn help_flags(&self) -> Value {
        let mut flags = self.dp();
        {
            flags["leadIn"] = json!(0.5);
            flags["startOpCooldown"] = json!(0.7);
        }
        flags
    }
    pub fn dp(&self) -> Value {
        let d = &self.config["dp"];
        json!({"dpInit":num(&d["init"],10.),"dpPerSec":num(&d["perSec"],1.),"dpMax":num(&d["max"],99.)})
    }
    pub fn unite(&self) -> Value {
        let u = &self.config["unite"];
        let t = &u["templates"];
        json!({"maxHelpers":positive_int(&u["maxHelpers"],2),"templates":
            t})
    }
    pub fn hidden_core(&self) -> Value {
        let h = &self.config["hiddenCore"];
        json!({"single":num(&h["single"],350.),"multi":num(&h["multi"],1200.),"minTeamLpExclusive":num(&h["minTeamLpExclusive"],1.),
            "difficulties": if h["difficulties"].is_array() { h["difficulties"].clone() } else { json!(["NORMAL","HARD","ABYSS"]) }})
    }
    pub fn diy_bring_limits(&self) -> Option<BTreeMap<i32, i32>> {
        // The limits apply only when the mode has the custom check entry step.
        self.custom_check_step()?;
        let out: BTreeMap<_, _> = entries(&self.config["diyBringLimits"])
            .filter_map(|(key, value)| {
                if !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()) {
                    Some((
                        key.parse::<i32>().ok()?,
                        int(value).filter(|n| (0..=12).contains(n))?,
                    ))
                } else {
                    None
                }
            })
            .collect();
        (!out.is_empty()).then_some(out)
    }
    fn custom_check_step(&self) -> Option<&Value> {
        array(&self.config["timers"]["enterSteps"])
            .iter()
            .find(|s| s["step"] == "CUSTOM_CHECK")
    }
    /// The bonds of a piece that keep it in the game while one of them is in: under the regulation draw its core bonds,
    /// if it has any.
    pub fn deciding_bonds<'a>(&self, rec: &'a Value) -> Vec<&'a str> {
        let bonds: Vec<_> = array(&rec["bonds"])
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let cores: Vec<_> = bonds
            .iter()
            .copied()
            .filter(|id| self.bond(id).is_some_and(|b| truthy(&b["isCore"])))
            .collect();
        if cores.is_empty() { bonds } else { cores }
    }
    pub fn bonds_exclude(&self, rec: &Value, off: &BTreeSet<&str>) -> bool {
        let relevant = self.deciding_bonds(rec);
        !relevant.is_empty() && relevant.iter().all(|id| off.contains(id))
    }
    pub fn bans(&self, difficulty: &str) -> (i32, i32) {
        let (core, addon) = match difficulty {
            "FUNNY" => (0, 1),
            "NORMAL" | "HARD" | "ABYSS" => (3, 4),
            _ => (0, 0),
        };
        let b = &self.config["bans"][difficulty];
        (
            int(&b["core"]).filter(|n| *n >= 0).unwrap_or(core),
            int(&b["addon"]).filter(|n| *n >= 0).unwrap_or(addon),
        )
    }
    pub fn band_draft(&self) -> Value {
        let b = &self.config["bandDraft"];
        json!({"skipsPerPlayer":int(&b["skipsPerPlayer"]).filter(|n| *n >= 0).unwrap_or(1),
            "timeoutBandId":b["timeoutBandId"].as_str().filter(|id| self.band(id).is_some()).unwrap_or(self.default_band_id())})
    }
    pub fn boss_weights(&self, hidden: bool) -> Vec<(&str, f64)> {
        entries(
            &self.mode()[if hidden {
                "hiddenBossWeights"
            } else {
                "bossWeights"
            }],
        )
        .filter(|(id, _)| self.boss(id).is_some())
        .map(|(id, v)| (id.as_str(), number(v)))
        .filter(|(_, weight)| *weight > 0.)
        .collect()
    }
    pub fn band_allowed(&self, id: &str) -> bool {
        self.band(id).is_some_and(|b| {
            !array(&b["inactiveModeIds"])
                .iter()
                .any(|id| id == &self.mode_id)
                && (!b["modeTypeList"].is_array()
                    || array(&b["modeTypeList"])
                        .iter()
                        .any(|ty| ty == if self.is_solo() { "SINGLE" } else { "MULTI" }))
        })
    }
    pub fn band_ids(&self) -> Vec<&str> {
        let mut ids: Vec<_> = entries(&self.raw["bands"])
            .filter(|(id, _)| self.band_allowed(id))
            .collect();
        ids.sort_by(|(a, ar), (b, br)| {
            num(&ar["sortId"], 99.)
                .total_cmp(&num(&br["sortId"], 99.))
                .then(a.cmp(b))
        });
        ids.into_iter().map(|(id, _)| id.as_str()).collect()
    }
    pub fn start_lp(&self, id: &str) -> i32 {
        positive_int(
            &self.band(id).unwrap_or(&Value::Null)["totalHp"],
            self.default_start_lp(),
        )
    }
    pub fn placeable_tokens(&self, id: &str, skill_index: Option<i32>) -> Vec<Value> {
        let chess = self.chess(id).unwrap_or(&Value::Null);
        array(&chess["tokens"])
            .iter()
            .filter_map(|tid| {
                let token = self.token(tid.as_str()?)?;
                if token["kind"] != "summon" || token["placeable"] != true {
                    return None;
                }
                let vs = &token["variants"];
                let base = id.strip_suffix("_b").map(|stem| format!("{stem}_a"));
                let v = vs
                    .get(id)
                    .filter(|v| !v.is_null())
                    .or_else(|| base.and_then(|base| vs.get(base)))
                    .unwrap_or(&Value::Null);
                if truthy(v) {
                    let by_skill = &v["bySkill"];
                    let alt = skill_index
                        .and_then(|idx| {
                            by_skill
                                .get(idx.to_string())
                                .or_else(|| by_skill.get(idx as usize))
                        })
                        .unwrap_or(&Value::Null);
                    let src = if alt["sources"].is_array() {
                        &alt["sources"]
                    } else {
                        &v["sources"]
                    };
                    if !array(src).iter().any(|s| s == "talent" || s == "skill") {
                        return None;
                    }
                }
                let count = positive_int(
                    &v["stats"]["deployLimit"],
                    positive_int(&token["deployLimit"], 1),
                )
                .min(9);
                Some(json!({"tokenId":tid,"count":count}))
            })
            .collect()
    }
}

pub fn status_key(status: &Value) -> String {
    ["phase", "level", "skillLevel", "equipLevel"]
        .into_iter()
        .zip([0, 1, 1, 0])
        .map(|(key, d)| int(&status[key]).unwrap_or(d).to_string())
        .collect::<Vec<_>>()
        .join("/")
}

// Compose the gameplay fields for the stand-in unit.
pub fn compose_unit_record(chess: &Value, backup: &Value, unit: &Value, form: &Value) -> Value {
    let mut out: Map<_, _> = [
        "chessId",
        "baseId",
        "goldenId",
        "isGolden",
        "tier",
        "identifier",
        "isHidden",
        "isDiy",
        "visible",
        "chessType",
        "backup",
        "shopSortId",
        "bonds",
        "garrisonIds",
        "price",
        "sellPrice",
        "upgradeNum",
        "upgradeChessId",
        "equipSlotNum",
        "recruitTierExempt",
        "status",
        "diyRequirement",
    ]
    .into_iter()
    .filter_map(|k| chess.get(k).map(|v| (k.into(), v.clone())))
    .collect();
    for (source, keys) in [
        (
            unit,
            &[
                "charId",
                "name",
                "appellation",
                "rarity",
                "profession",
                "subProfessionId",
                "subProfessionName",
                "position",
                "nationId",
            ][..],
        ),
        (
            form,
            &[
                "immunities",
                "rangeId",
                "rangeGrid",
                "dmgType",
                "attackKind",
                "projectile",
                "canHitFly",
                "targetPriority",
            ][..],
        ),
    ] {
        for &key in keys {
            if let Some(v) = source.get(key) {
                out.insert(key.into(), v.clone());
            }
        }
    }
    if form["placeOnRanged"] == true {
        out.insert("placeOnRanged".into(), json!(true));
    }
    let level = int(&chess["status"]["equipLevel"]).unwrap_or(0);
    let skill_index = int(&backup["skillIndex"]);
    let selected_module = backup["uniEquipId"].as_str().filter(|id| !id.is_empty());
    let module = selected_module.and_then(|id| {
        array(&form["modules"])
            .iter()
            .find(|m| m["uniEquipId"] == id)
    });
    let skill = array(&form["skills"])
        .iter()
        .find(|s| skill_index.is_some() && int(&s["index"]) == skill_index);
    let mut stats = form["stats"].clone();
    if let Some(m) = module {
        if !stats.is_object() {
            stats = json!({});
        }
        for (field, v) in entries(&m["attr"]) {
            let n = num(&stats[field], 0.) + num(v, 0.);
            stats[field] = json!(if n.fract() == 0. || n.abs() >= 1e6 {
                n
            } else {
                (n * 1e6 + 0.5).floor() / 1e6
            });
        }
    }
    let talents = compose_talents(
        &form["talents"],
        module.map_or(&Value::Null, |m| &m["talentChanges"]),
    );
    let known = array(&form["tokens"]);
    let mut tokens: Vec<_> = array(&form["displayTokens"])
        .iter()
        .chain(skill.map(|s| &s["overrideTokenKey"]))
        .chain(talents.iter().map(|t| &t["tokenKey"]))
        .filter(|v| truthy(v) && known.contains(v))
        .filter_map(Value::as_str)
        .collect();
    tokens.sort_by(|a, b| natural_cmp(a, b));
    tokens.dedup();
    let metadata = selected_module.map(|id| &unit["moduleNames"][id]);
    let module_view = if selected_module.is_some() || level > 0 {
        json!({"id":selected_module,"name":metadata.and_then(|m| m.get("name")), "type":metadata.and_then(|m| m.get("typeName")),
            "level":level,"active":level>0 && module.is_some()})
    } else {
        Value::Null
    };
    let skills: Vec<_> = array(&form["skills"])
        .iter()
        .map(|s| {
            let mut s = s.clone();
            s["isDefault"] = json!(skill_index.is_some() && int(&s["index"]) == skill_index);
            s
        })
        .collect();
    let trait_rec = module
        .map(|m| &m["traitOverride"])
        .filter(|v| truthy(v))
        .or_else(|| form.get("trait"));
    if let Some(trait_rec) = trait_rec {
        out.insert("trait".into(), trait_rec.clone());
    }
    if !stats.is_null() || form.get("stats").is_some() {
        out.insert("stats".into(), stats);
    }
    out.extend([
        ("skill".into(), json!(skill)),
        ("skills".into(), json!(skills)),
        ("module".into(), module_view),
        ("talents".into(), json!(talents)),
        ("tokens".into(), json!(tokens)),
    ]);
    if truthy(&chess["isGolden"]) && level > 0 {
        for (source, target) in [
            ("stats", "statsBase"),
            ("trait", "traitBase"),
            ("talents", "talentsBase"),
        ] {
            if let Some(v) = form.get(source) {
                out.insert(
                    target.into(),
                    if source == "talents" {
                        strip_potential(v)
                    } else {
                        v.clone()
                    },
                );
            }
        }
        let modules: Vec<_> = array(&form["modules"])
            .iter()
            .map(|m| {
                let mut m = strip_potential(m);
                m["isDefault"] = json!(m["uniEquipId"].as_str() == selected_module);
                m
            })
            .collect();
        out.insert("modules".into(), json!(modules));
    }
    for key in [
        "kitRef",
        "skillSpec",
        "talentMods",
        "dsl",
        "pluginId",
        "origin",
    ] {
        if let Some(v) = form
            .get(key)
            .filter(|v| !v.is_null())
            .or_else(|| unit.get(key))
        {
            out.insert(key.into(), v.clone());
        }
    }
    Value::Object(out)
}

fn strip_potential(v: &Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| !matches!(k.as_str(), "potDown" | "potMin" | "potBelow"))
                .map(|(k, v)| (k.clone(), strip_potential(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(strip_potential).collect()),
        _ => v.clone(),
    }
}

fn compose_talents(base: &Value, changes: &Value) -> Vec<Value> {
    let without_chain = |v: &Value| -> Map<String, Value> {
        entries(v)
            .filter(|(k, _)| !matches!(k.as_str(), "potMin" | "potBelow"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    let mut talents: Vec<_> = array(base)
        .iter()
        .map(|v| Value::Object(without_chain(v)))
        .collect();
    for ch in array(changes) {
        let mut row = without_chain(ch);
        if let Some(index) = row.shift_remove("talentIndex") {
            row.insert("index".into(), index);
        }
        row.insert("fromModule".into(), json!(true));
        let mut rec = Value::Object(row);
        let idx = int(&rec["index"]).filter(|n| *n >= 0);
        if let Some(old) = talents
            .iter_mut()
            .find(|x| idx.is_some() && int(&x["index"]) == idx)
        {
            for key in ["name", "desc", "descRaw", "rangeGrid", "tokenKey"] {
                let use_old = if matches!(key, "desc" | "descRaw") {
                    rec[key].is_null()
                } else {
                    !truthy(&rec[key])
                };
                if use_old {
                    if let Some(v) = old.get(key) {
                        rec[key] = v.clone();
                    } else {
                        rec.as_object_mut().unwrap().shift_remove(key);
                    }
                }
            }
            for key in ["bb", "bbStr"] {
                let mut merged = old[key].as_object().cloned().unwrap_or_default();
                merged.extend(entries(&rec[key]).map(|(k, v)| (k.clone(), v.clone())));
                rec[key] = Value::Object(merged);
            }
            let hidden = if truthy(&old["hidden"]) {
                rec.get("hidden")
            } else {
                old.get("hidden")
            }
            .cloned();
            if let Some(v) = hidden {
                rec["hidden"] = v;
            } else {
                rec.as_object_mut().unwrap().shift_remove("hidden");
            }
            *old = rec;
        } else {
            talents.push(rec);
        }
    }
    talents.retain(|t| {
        truthy(&t["name"])
            || truthy(&t["desc"])
            || entries(&t["bb"]).next().is_some()
            || truthy(&t["tokenKey"])
    });
    talents
}

// Natural order: runs of digits compare as numbers. The season's token ids are ASCII.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while let (Some(&ac), Some(&bc)) = (a.first(), b.first()) {
        if ac.is_ascii_digit() && bc.is_ascii_digit() {
            let al = a.iter().take_while(|c| c.is_ascii_digit()).count();
            let bl = b.iter().take_while(|c| c.is_ascii_digit()).count();
            let ax = &a[..al];
            let bx = &b[..bl];
            let ax = &ax[ax.iter().take_while(|&&c| c == b'0').count()..];
            let bx = &bx[bx.iter().take_while(|&&c| c == b'0').count()..];
            let cmp = ax.len().cmp(&bx.len()).then(ax.cmp(bx));
            if !cmp.is_eq() {
                return cmp;
            }
            a = &a[al..];
            b = &b[bl..];
        } else {
            let cmp = ac.cmp(&bc);
            if !cmp.is_eq() {
                return cmp;
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len())
}

#[cfg(test)]
mod mode_tests {
    use super::*;

    fn clock_tables() -> Modes {
        let rounds = json!({
            "2": {"combatTimeLimit": 45}, "6": {"combatTimeLimit": 70}, "7": {"combatTimeLimit": 85},
            "8": {"combatTimeLimit": 85, "levelMaxPlayTime": 85}, "13": {"combatTimeLimit": 115},
            "14": {"levelMaxPlayTime": 120, "isBoss": true},
            "15": {"levelMaxPlayTime": 95, "isBoss": true, "isHidden": true}
        });
        let config = json!({"version": {"id": crate::Season::VERSION}, "bossOvertimeAfter": 150,
            "bossOvertimeDrainPerSec": 1,
            "modes": {"mode_single_20": {"rounds": rounds}, (HARD): {"rounds": rounds}}});
        Modes::new(Arc::new(json!({"config": config})))
    }

    #[test]
    fn leader_overtime_counts_entry_but_does_not_delay_the_field() {
        let device = clock_tables();
        assert_eq!(device.get(HARD).unwrap().boss_overtime_start(14), 115.);
        assert_eq!(device.get(HARD).unwrap().boss_overtime_start(15), 90.);
        let gd = device.get("mode_single_20").unwrap();
        let start = Some(gd.boss_overtime_start(14));
        assert_eq!(gd.boss_level_time(14), Some(120.));
        let lead_in = |round, frame| gd.fight_flags(round, frame)["leadIn"].as_f64().unwrap();
        assert!((lead_in(14, Frame::LEADER) - 3.95).abs() < 1e-9);
        assert_eq!(gd.boss_overtime_start(15), 90.);
        assert_eq!(gd.boss_overtime_start(8), 85.);
        assert_eq!(gd.boss_overtime_due(173.99, start), 0.);
        assert_eq!(gd.boss_overtime_due(174., start), 1.);
        assert_eq!(gd.boss_overtime_due(175.5, start), 2.);
    }

    #[test]
    fn ordinary_battles_run_at_double_speed_and_leader_rounds_at_one_and_a_half() {
        for mode in ["mode_single_20", HARD] {
            let gd = clock_tables().get(mode).unwrap();
            let flag = |round, frame, key| gd.fight_flags(round, frame)[key].as_f64().unwrap();
            assert!((flag(8, Frame::FIELD, "leadIn") - 3.3 - 1. / 30.).abs() < 1e-9);
            assert!((flag(14, Frame::LEADER, "startOpCooldown") - 4.15).abs() < 1e-9);
            assert_eq!(gd.combat_time_limit(8), 170.);
            assert_eq!(gd.boss_level_time(14), Some(120.));
            let after = Some(gd.boss_overtime_start(14));
            let entry = 7.5; // 5 seconds at 1.5x
            assert_eq!(gd.boss_overtime_start(13), 150.);
            assert_eq!(gd.boss_overtime_due(181.4 - entry, after), 0.);
            assert_eq!(gd.boss_overtime_due(181.5 - entry, after), 1.);
            assert_eq!(gd.boss_overtime_due(213.5 - entry, after), 22.);
        }
    }

    #[test]
    fn rounds_with_their_own_countdown_override_the_tables() {
        assert_eq!(
            [(6, 70.), (7, 85.), (8, 85.), (7, 90.)].map(|(r, listed)| round_clock(r, listed)),
            [70., 70., 85., 90.]
        );
        let gd = clock_tables().get(HARD).unwrap();
        assert_eq!(
            [6, 7, 8].map(|r| gd.combat_time_limit_real(r)),
            [70., 70., 85.]
        );
        assert_eq!(
            [6, 7, 8].map(|r| gd.combat_time_limit(r)),
            [140., 140., 170.]
        );
        assert_eq!(
            [1, 2, 3, 5, 6, 13].map(|r| gd.unite_time_limit(r)),
            [80., 80., 120., 120., 160., 160.]
        );
    }

    #[test]
    fn mode_views_are_cached_per_season() {
        let modes = clock_tables();
        assert!(Arc::ptr_eq(
            &modes.get(HARD).unwrap(),
            &modes.get(HARD).unwrap()
        ));
        assert!(modes.get("unknown").is_err());
    }

    #[test]
    fn round_rows_carry_movement_and_attack_speed() {
        let row = json!({"3": {"hp": 4, "atk": 3, "speed": 1.15, "aspdAdd": 10, "supplyHp": 2}});
        let modes = Modes::new(Arc::new(
            json!({"config":{"version":{"id":crate::Season::VERSION},"modes":{
                (HARD): {"enemyScale":row}, (ABYSS): {"enemyScale":row}, "mode_single_8":{"enemyScale":row}
            }}}),
        ));
        for mode in ["mode_single_8", ABYSS, HARD] {
            assert_eq!(
                modes.get(mode).unwrap().enemy_scale(3),
                json!({"hpMul":4., "atkMul":3., "speedMul":1.15, "aspdAdd":10, "supplyHpMul":2.})
            );
        }
    }

    // Toy effects in the shape of effects.json: "a" is an assault effect (round list only), "s" a supply
    // line (round list plus devices), "m" splits its attack and health like aceffect_enemy_38.
    fn toy_effects() -> Value {
        let round = ROUND_EFFECT_EXCLUDED.join("|");
        let supply = format!("{round}|enemy_dev_1|enemy_dev_2");
        let effect = |buffs: Value| json!({"effectType": "ENEMY", "counterType": "NONE", "continuedRound": -1, "buffs": buffs});
        let buff = |bb: Value, list: &str| json!({"key": "enemy_attribute_mul", "countType": "NONE", "bb": bb, "bbStr": {"enemy_exclude": list}});
        json!({
            "aceffect_enemy_a": effect(json!([buff(json!({"atk": 1.5, "max_hp": 2.}), &round)])),
            "aceffect_enemy_s": effect(json!([buff(json!({"max_hp": 3.}), &supply)])),
            "aceffect_enemy_m": effect(json!([
                buff(json!({"atk": 2.}), &round),
                buff(json!({"max_hp": 5.}), &supply)
            ])),
            "aceffect_enemy_bad": effect(json!([buff(json!({"atk": 2.}), &supply)])),
            "aceffect_enemy_empty": effect(json!([])),
            "aceffect_enemy_counted": effect(json!([{"key": "enemy_attribute_mul", "countType": "ROUND",
                "bb": {"atk": 2.}, "bbStr": {"enemy_exclude": round}}]))
        })
    }

    #[test]
    fn recorded_rows_carry_each_effect_under_its_own_exclusion_list() {
        let raw = json!({"effects": toy_effects()});
        let rows = solo_scale_rows(&raw, &[&["a"], &[], &["s", "a"], &["m"]]).unwrap();
        let row = |r: &str, k: &str| rows[r][k].as_f64().unwrap_or(1.);
        assert_eq!(
            (row("1", "hp"), row("1", "atk"), row("1", "supplyHp")),
            (2., 1.5, 1.)
        );
        assert_eq!(rows["2"], rows["1"]);
        assert_eq!(
            (row("3", "hp"), row("3", "atk"), row("3", "supplyHp")),
            (12., 2.25, 3.)
        );
        assert_eq!(
            (row("4", "hp"), row("4", "atk"), row("4", "supplyHp")),
            (60., 4.5, 15.)
        );
        // Devices keep only the assault health: hp / supplyHp.
        assert_eq!(row("4", "hp") / row("4", "supplyHp"), 4.);
        assert_eq!(
            (rows["4"]["kHp"].clone(), rows["4"]["kAtk"].clone()),
            (json!(4), json!(3))
        );
        assert_eq!(rows["4"]["excludeEffect"], "aceffect_enemy_a");
        assert!(
            solo_scale_rows(&raw, &[&["bad"]])
                .unwrap_err()
                .contains("skips devices")
        );
        for id in ["missing", "empty", "counted"] {
            assert!(solo_scale_rows(&raw, &[&[id]]).is_err(), "{id}");
        }
        let mut player = raw.clone();
        player["effects"]["aceffect_enemy_a"]["effectType"] = json!("PLAYER");
        assert!(solo_scale_rows(&player, &[&["a"]]).is_err());
    }

    #[test]
    fn only_a_scheduled_solo_level_leaves_its_table() {
        let stale = json!({"1": {"hp": 1., "atk": 1., "speed": 1.}});
        let mut effects = toy_effects();
        for id in SOLO_SERVER_SCHEDULES.iter().flat_map(|(_, rounds)| rounds.iter()).flat_map(|r| r.iter()) {
            effects[format!("aceffect_enemy_{id}")] = effects["aceffect_enemy_a"].clone();
        }
        let raw = json!({"effects": effects, "config": {
            "version": {"id": crate::Season::VERSION},
            "modes": {
                (ABYSS): {"enemyScale": stale},
                "mode_single_9":  {"enemyScale": stale},
                "mode_single_14": {"enemyScale": stale},
                "mode_single_15": {"enemyScale": stale},
                "mode_single_20": {"enemyScale": stale}
            }
        }});
        for id in [ABYSS, "mode_single_9", "mode_single_14"] {
            assert!(scheduled_solo_scale(&raw, id).unwrap().is_none(), "{id}");
        }
        for id in ["mode_single_15", "mode_single_20"] {
            let rows = scheduled_solo_scale(&raw, id).unwrap().unwrap();
            assert_eq!(rows["1"]["hp"], 2.);
        }
    }

    #[test]
    fn solo_scale_refuses_a_schedule_it_cannot_read() {
        let raw = json!({"config": {
            "version": {"id": crate::Season::VERSION},
            "modes": {"mode_single_20": {"enemyScale": {"1": {"hp": 1.}}}}
        }});
        let modes = Modes::new(Arc::new(raw));
        let err = modes.get("mode_single_20").err().unwrap();
        assert!(err.contains("solo level 20 schedule"), "{err}");
    }
}
