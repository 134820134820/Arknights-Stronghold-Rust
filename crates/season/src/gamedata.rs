use crate::{array, bonds::BondRules, entries, int, num, number, positive_int, truthy};
use serde_json::{Map, Value, json};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const INCOME: [f64; 16] = [
    0., 4., 5., 6., 7., 8., 9., 10., 11., 12., 12., 12., 12., 12., 12., 12.,
];
const CHESS_PRICE: [f64; 6] = [2., 3., 3., 3., 4., 4.];
const POOL_COPIES: [i32; 6] = [12, 14, 18, 16, 8, 5];
const UPGRADE_PRICES: [f64; 5] = [5., 8., 11., 12., 13.];
const SHOP_CHESS_SLOTS: [i32; 6] = [3, 4, 4, 5, 5, 5];
// Fight clocks (combatTimeLimit, levelMaxPlayTime, bossOvertimeAfter) are listed in real countdown
// seconds, while internal battle simulation time advances faster than the countdown:
//
// - Ordinary and joint fights advance at 2.0x battle time per countdown second (e.g. an 85 s clock
//   corresponds to 170 battle seconds before remaining enemies are counted as leaked).
// - Leader rounds advance at 1.5x battle time per countdown second (a 120 s clock corresponds to
//   180 battle seconds before overtime drains 1 LP per real second).
pub const COMBAT_TIME_SCALE: f64 = 2.;
pub const LEADER_TIME_SCALE: f64 = 1.5;
/// Legacy uniform scale: applies 2.0x to every fight clock, including leader rounds.
pub const REFERENCE_COMBAT_TIME_SCALE: f64 = 2.;
pub const COMBAT_TIME_SCALE_ENV: &str = "SIMCORE_COMBAT_TIME_SCALE";

// Round-specific countdown corrections applied on top of season tables without modifying table JSON:
// (round, table_seconds, corrected_seconds).
const DEVICE_ROUND_CLOCKS: [(i32, f64, f64); 1] = [(7, 85., 70.)];
// Co-op joint fight countdown limits by starting round: (from_round, countdown_seconds).
const DEVICE_UNITE_CLOCKS: [(i32, f64); 3] = [(1, 40.), (3, 60.), (6, 80.)];

/// How a season's fights interpret their countdown clocks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FightClocks {
    /// Default calibrated clocks: 2.0x ordinary/joint, 1.5x leader, with round 7 and joint limits.
    Device,
    /// Uniform factor applied to every listed clock, using the round limit for joint fights.
    /// Requested via `combatTimeScale` in config or `SIMCORE_COMBAT_TIME_SCALE` in the environment.
    Uniform(f64),
}

impl FightClocks {
    pub const REFERENCE: Self = Self::Uniform(REFERENCE_COMBAT_TIME_SCALE);
    /// Fight seconds per second of the clock in ordinary and joint fights.
    pub fn combat(self) -> f64 {
        match self {
            Self::Device => COMBAT_TIME_SCALE,
            Self::Uniform(scale) => scale,
        }
    }
    /// Fight seconds per second of the clock in leader rounds.
    pub fn leader(self) -> f64 {
        match self {
            Self::Device => LEADER_TIME_SCALE,
            Self::Uniform(scale) => scale,
        }
    }
    /// The reading of a season: its config's `combatTimeScale`, else the process's.
    pub fn of(config: &Value) -> Self {
        positive(&config["combatTimeScale"])
            .map_or_else(|| process_fight_clocks(Self::Device), Self::Uniform)
    }
    // The live-client figure for round `r`, whose table lists `listed`. Only the 2.8.01 season table
    // is corrected.
    fn round_clock(self, live_season: bool, r: i32, listed: f64) -> f64 {
        if self != Self::Device || !live_season {
            return listed;
        }
        DEVICE_ROUND_CLOCKS
            .iter()
            .find(|(round, table, _)| *round == r && *table == listed)
            .map_or(listed, |(_, _, device)| *device)
    }
    // The joint fight's clock in round `r`, whose own wave is limited to `wave_limit` battle seconds.
    // Under Uniform clocks, the joint fight inherits `wave_limit`.
    fn unite_time_limit(self, r: i32, wave_limit: f64) -> f64 {
        if self != Self::Device {
            return wave_limit;
        }
        let clock = DEVICE_UNITE_CLOCKS
            .iter()
            .rev()
            .find(|(from, _)| r >= *from)
            .map_or(DEVICE_UNITE_CLOCKS[0].1, |(_, seconds)| *seconds);
        clock * self.combat()
    }
}

fn parse_combat_time_scale(raw: &str) -> Result<f64, String> {
    match raw.trim().parse::<f64>() {
        Ok(scale) if scale.is_finite() && scale > 0. => Ok(scale),
        _ => Err(format!(
            "{COMBAT_TIME_SCALE_ENV}={raw:?} is not a positive number (2 is the reference's reading of the \
             fight clocks; unset it for the device's)"
        )),
    }
}

/// Parse `SIMCORE_COMBAT_TIME_SCALE`. Returns `Err` on a non-positive/unparseable value; note that
/// `FightClocks::of` logs a warning and falls back to `FightClocks::Device` if an invalid value is set.
pub fn combat_time_scale_env() -> Result<Option<f64>, String> {
    match std::env::var(COMBAT_TIME_SCALE_ENV) {
        Ok(raw) => parse_combat_time_scale(&raw).map(Some),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(raw)) => {
            parse_combat_time_scale(&raw.to_string_lossy()).map(Some)
        }
    }
}

// Process-wide clock reading for seasons whose config omits `combatTimeScale`.
fn process_fight_clocks(default: FightClocks) -> FightClocks {
    static CLOCKS: std::sync::OnceLock<FightClocks> = std::sync::OnceLock::new();
    *CLOCKS.get_or_init(|| match combat_time_scale_env() {
        Ok(Some(scale)) => FightClocks::Uniform(scale),
        Ok(None) => default,
        Err(error) => {
            eprintln!("simcore: {error}; ignored");
            default
        }
    })
}

const FUNNY: &str = "mode_multi_funny";
const NORMAL: &str = "mode_multi_normal";
const HARD: &str = "mode_multi_hard";
const ABYSS: &str = "mode_multi_abyss";
const SOLO_SCALE_ANCHORS: [(f64, &str); 4] =
    [(8., FUNNY), (13., NORMAL), (19., HARD), (20., ABYSS)];

fn solo_scale_override() -> Option<Option<f64>> {
    match std::env::var("SIMCORE_SOLO_SCALE").ok().as_deref() {
        Some("shipped") | Some("off") | Some("0") => return Some(None),
        _ => {}
    }
    if let Ok(s) = std::env::var("SIMCORE_SOLO_SCALE_SHIFT")
        && let Ok(v) = s.parse::<f64>()
        && v.is_finite()
    {
        return Some(Some(v));
    }
    None
}

fn round_decimals(x: f64, scale: f64) -> f64 {
    (x * scale).round() / scale
}

/// Fit solo levels 9..20 enemyScale geometrically between co-op difficulty anchors
/// (solo N -> intensity N-1; co-op anchors at 8/13/19/20) when shipped tables carry duplicated
/// solo 15..20 rows, without mutating `config.json`.
fn fit_solo_enemy_scale(raw: &Value, mode_id: &str) -> Option<Value> {
    fit_solo_enemy_scale_with(raw, mode_id, solo_scale_override())
}

fn fit_solo_enemy_scale_with(
    raw: &Value,
    mode_id: &str,
    override_opt: Option<Option<f64>>,
) -> Option<Value> {
    if raw["config"]["version"]["id"] != crate::Season::VERSION {
        return None;
    }
    let level: i32 = mode_id.strip_prefix("mode_single_")?.parse().ok()?;
    if !(9..=20).contains(&level) {
        return None;
    }
    let modes = &raw["config"]["modes"];
    let mode_es = modes[mode_id]["enemyScale"].as_object()?;
    let shift = match override_opt {
        Some(None) => return None,
        Some(Some(s)) => s,
        None => {
            // Only synthesize when shipped data still carries duplicated 15..20 rows;
            // pre-fitted or future updated tables pass through unchanged.
            let ref_es = &modes["mode_single_15"]["enemyScale"];
            if !ref_es.is_object()
                || !(16..=20).all(|n| &modes[format!("mode_single_{n}")]["enemyScale"] == ref_es)
            {
                return None;
            }
            0.
        }
    };
    let at = (f64::from(level) - 1.) + shift;
    if at < SOLO_SCALE_ANCHORS[0].0 {
        return None;
    }
    let at = at.min(SOLO_SCALE_ANCHORS[SOLO_SCALE_ANCHORS.len() - 1].0);
    for &(_, anchor_id) in &SOLO_SCALE_ANCHORS {
        if !modes[anchor_id]["enemyScale"].is_object() {
            return None;
        }
    }
    let ((low, lower_id), (high, upper_id)) = SOLO_SCALE_ANCHORS
        .windows(2)
        .find_map(|w| (w[0].0 <= at && at <= w[1].0).then_some((w[0], w[1])))?;
    let lower = modes[lower_id]["enemyScale"].as_object()?;
    let upper = modes[upper_id]["enemyScale"].as_object()?;
    let last_key = lower
        .keys()
        .filter_map(|k| k.parse::<i32>().ok().map(|n| (n, k)))
        .max_by_key(|(n, _)| *n)?
        .1;
    let last = &lower[last_key];
    let share = (at - low) / (high - low);

    let mut out = Map::new();
    for round in mode_es.keys() {
        let Some(hi) = upper.get(round) else {
            continue;
        };
        let lo = lower.get(round).unwrap_or(last);
        let mut row = if share >= 0.5 { hi.clone() } else { lo.clone() };
        if let Some(obj) = row.as_object_mut() {
            for key in ["hp", "atk", "speed", "supplyHp"] {
                let a = num(&lo[key], 1.).max(1e-9);
                let b = num(&hi[key], 1.).max(1e-9);
                let val = round_decimals(a.powf(1. - share) * b.powf(share), 1e6);
                if key == "supplyHp" && (val - 1.).abs() < 1e-9 {
                    obj.remove(key);
                } else {
                    obj.insert(key.into(), json!(val));
                }
            }
            if lo.get("aspdAdd").is_some() || hi.get("aspdAdd").is_some() {
                let val = round_decimals(
                    num(&lo["aspdAdd"], 0.) * (1. - share) + num(&hi["aspdAdd"], 0.) * share,
                    1e3,
                );
                obj.insert("aspdAdd".into(), json!(val));
            }
        }
        out.insert(round.clone(), row);
    }
    Some(Value::Object(out))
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

// Recursive merge: objects merge by key, scalars and arrays replace.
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

// Shop item eligibility check.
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

// Maximum shop offer slots per round.
pub const MAX_OFFER_SLOTS: i32 = 6;

pub struct SeasonTables {
    raw: Arc<Value>,
    pub visible_chess: Vec<String>,
    pub shop_items_by_tier: BTreeMap<i32, Vec<String>>,
    pub bond_ids: Vec<String>,
    fixed_gift_items: BTreeSet<String>,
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
        Self {
            raw,
            visible_chess,
            shop_items_by_tier,
            bond_ids,
            fixed_gift_items,
        }
    }
}

pub struct ModeTables {
    tables: Arc<SeasonTables>,
    config: Value,
    empty_object: Value,
    mode_id: String,
    fitted_enemies: Option<Value>,
    pub bond_rules: BondRules,
    pub mode_inactive_bonds: BTreeSet<String>,
    pub inactive_enemies: BTreeSet<String>,
}

impl std::ops::Deref for ModeTables {
    type Target = SeasonTables;
    fn deref(&self) -> &SeasonTables {
        &self.tables
    }
}

pub struct GameData {
    base: Arc<ModeTables>,
    mixed: Option<MixedScale>,
}

impl std::ops::Deref for GameData {
    type Target = ModeTables;
    fn deref(&self) -> &ModeTables {
        &self.base
    }
}

pub struct Modes {
    tables: Arc<SeasonTables>,
    views: BTreeMap<String, std::sync::OnceLock<Arc<ModeTables>>>,
}

struct MixedScale {
    enemies: Value,
    boss_hp: BTreeMap<String, f64>,
}

impl Modes {
    pub(super) fn raw(&self) -> &Arc<Value> {
        &self.tables.raw
    }
    pub fn new(raw: Arc<Value>) -> Self {
        let views = entries(&raw["config"]["modes"])
            .map(|(id, _)| (id.clone(), Default::default()))
            .collect();
        Self {
            views,
            tables: Arc::new(SeasonTables::new(raw)),
        }
    }
    /// The one reading of the fight clocks every mode of this season plays, for callers that label what they
    /// produce with it. A mode can override config keys; modes that would read the clocks differently are
    /// refused.
    pub fn fight_clocks(&self) -> Result<FightClocks, String> {
        let config = &self.tables.raw["config"];
        let clocks = FightClocks::of(config);
        match entries(&config["modes"])
            .find(|(_, mode)| !mode["combatTimeScale"].is_null() && FightClocks::of(mode) != clocks)
        {
            Some((id, _)) => Err(format!(
                "mode {id} overrides combatTimeScale; one season plays one reading of the fight clocks"
            )),
            None => Ok(clocks),
        }
    }
    fn fixed(&self, id: &str) -> Result<GameData, String> {
        let base = self
            .views
            .get(id)
            .ok_or("unknown game mode")?
            .get_or_init(|| GameData::from_tables(self.tables.clone(), id).base);
        // Match snapshots clone a game-local handle; only the immutable tables cross games.
        Ok(GameData {
            base: base.clone(),
            mixed: None,
        })
    }

    // Interpolate mixed difficulty mode tables for continuous mix values in [0, 2].
    pub fn get(&self, id: &str, mix: Option<f64>) -> Result<Arc<GameData>, String> {
        if mix.is_some_and(|v| id != HARD || !(0. ..=2.).contains(&v)) {
            return Err("invalid mix or tier".into());
        }
        let abyss = mix.is_some_and(|v| v > 1.);
        let mut base = self.fixed(if abyss { ABYSS } else { id })?;
        let Some(v) = mix.filter(|v| *v != 1. && *v != 2.) else {
            return Ok(Arc::new(base));
        };
        let low = if abyss {
            self.fixed(HARD)?
        } else {
            self.fixed(NORMAL)
                .unwrap_or_else(|_| GameData::from_tables(self.tables.clone(), NORMAL))
        };
        let blend = |a: f64, b: f64| {
            if abyss {
                a + (b - a) * (v - 1.)
            } else if v == 0. {
                a
            } else {
                a * (b / a).powf(v)
            }
        };
        let keys: &[_] = if abyss {
            &["hp", "atk", "speed"]
        } else {
            &["hp", "atk", "supplyHp"]
        };
        let low_enemies = &low.mode()["enemyScale"];
        let mut enemies = base.mode()["enemyScale"].clone();
        if abyss {
            for (round, _) in entries(low_enemies) {
                if enemies.get(round).is_none() {
                    enemies[round] = json!({});
                }
            }
        }
        if let Some(rows) = enemies.as_object_mut() {
            for (round, row) in rows {
                for &k in keys {
                    row[k] = json!(blend(num(&low_enemies[round][k], 1.), num(&row[k], 1.)));
                }
            }
        }
        let boss_hp_at = |gd: &GameData, id| {
            if abyss {
                gd.boss_base_hp(id)
            } else {
                gd.boss_pool_hp(id, Some(1.))
            }
        };
        let boss_hp = entries(&base.raw()["bosses"])
            .map(|(id, _)| {
                (
                    id.clone(),
                    blend(boss_hp_at(&low, id), boss_hp_at(&base, id)),
                )
            })
            .collect();
        base.mixed = Some(MixedScale { enemies, boss_hp });
        Ok(Arc::new(base))
    }
}

impl GameData {
    pub fn new(raw: Arc<Value>, mode_id: &str) -> Self {
        Self::from_tables(Arc::new(SeasonTables::new(raw)), mode_id)
    }
    fn from_tables(tables: Arc<SeasonTables>, mode_id: &str) -> Self {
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
        let fitted_enemies = fit_solo_enemy_scale(raw, mode_id);
        Self {
            base: Arc::new(ModeTables {
                tables,
                config,
                empty_object: json!({}),
                mode_id: mode_id.into(),
                fitted_enemies,
                bond_rules,
                mode_inactive_bonds,
                inactive_enemies,
            }),
            mixed: None,
        }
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
    pub fn item(&self, id: &str) -> Option<&Value> {
        own(&self.raw["items"], id)
    }
    pub fn bond(&self, id: &str) -> Option<&Value> {
        own(&self.raw["bonds"], id)
    }
    /// bondInfoDict noStack (调和, 协防干员, 独行, 绝技 in V3_1): a bond without layers.
    pub fn no_stack(&self, id: &str) -> bool {
        self.bond(id).is_some_and(|r| r["noStack"] == true)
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

    pub fn boss_hp_mul(&self, _id: &str) -> f64 {
        1.
    }
    pub fn boss_pool_hp(&self, id: &str, alive: Option<f64>) -> f64 {
        let base = self
            .mixed
            .as_ref()
            .and_then(|m| m.boss_hp.get(id).copied())
            .filter(|n| n.is_finite())
            .unwrap_or_else(|| self.boss_base_hp(id));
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
        // Resolve stand-in body at this chess's training status.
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
    pub fn bench_size(&self) -> i32 {
        positive_int(&self.economy()["benchSize"], 10)
    }
    pub fn temp_size(&self) -> i32 {
        positive_int(&self.economy()["tempSize"], 5)
    }
    pub fn deploy_cap(&self) -> i32 {
        positive_int(&self.economy()["deployCap"], 8)
    }
    pub fn equip_per_chess(&self) -> i32 {
        positive_int(&self.economy()["equipPerChess"], 2)
    }
    pub fn equip_slots(&self, id: &str) -> i32 {
        // Equipment slot capacity for a chess piece.
        positive_int(
            &self.chess(id).unwrap_or(&Value::Null)["equipSlotNum"],
            self.equip_per_chess(),
        )
    }
    pub fn max_arts_per_round(&self) -> i32 {
        positive_int(&self.economy()["maxArtsPerRound"], 2)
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
        // Earlier V3_1_1 exports carried the removed V2 default.
        if configured == "band_bldsk"
            && self.config["version"]["id"] == crate::Season::VERSION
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
        let count = if ov.is_null() {
            &e["itemPoolCopies"][int(&rec["tier"])?.to_string()]
        } else {
            ov
        };
        int(count).filter(|n| *n >= 0)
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
    pub fn prep_time(&self, r: i32) -> Option<f64> {
        self.round_cfg(r).map_or_else(
            || (!self.is_solo()).then_some(90.),
            |rc| positive(&rc["prepTime"]),
        )
    }
    /// Round `r`'s clock as the device shows it, in the clock's seconds.
    pub fn combat_time_limit_real(&self, r: i32) -> f64 {
        let listed = self
            .round_cfg(r)
            .and_then(|rc| positive(&rc["combatTimeLimit"]))
            .or_else(|| positive(&self.mode()["combatTimeLimit"][r.to_string()]))
            .unwrap_or(60.);
        let live_season = self.config["version"]["id"] == crate::Season::VERSION;
        self.fight_clocks().round_clock(live_season, r, listed)
    }
    /// Round `r`'s limit in the fight's own seconds.
    pub fn combat_time_limit(&self, r: i32) -> f64 {
        self.combat_time_limit_real(r) * self.combat_time_scale()
    }
    pub fn fight_clocks(&self) -> FightClocks {
        FightClocks::of(&self.config)
    }
    pub fn combat_time_scale(&self) -> f64 {
        self.fight_clocks().combat()
    }
    pub fn leader_time_scale(&self) -> f64 {
        self.fight_clocks().leader()
    }
    /// The joint fight's limit in round `r`, in the fight's own seconds, given the limit of the round's wave.
    pub fn unite_time_limit(&self, r: i32, wave_limit: f64) -> f64 {
        self.fight_clocks().unite_time_limit(r, wave_limit)
    }
    pub fn boss_level_time(&self, r: i32) -> Option<f64> {
        self.round_cfg(r)
            .and_then(|rc| positive(&rc["levelMaxPlayTime"]))
    }
    /// The second of round `r`'s leader fight from which the life drains: the round's own clock, else the
    /// season's `bossOvertimeAfter`. In the clock's seconds, before `leader_time_scale`.
    pub fn boss_overtime_start(&self, r: i32) -> f64 {
        self.boss_level_time(r)
            .unwrap_or_else(|| self.boss_overtime_after_real())
    }
    pub fn base_enemy_scale(&self, r: i32) -> Value {
        let scales = self
            .mixed
            .as_ref()
            .map(|m| &m.enemies)
            .or(self.base.fitted_enemies.as_ref())
            .unwrap_or_else(|| &self.mode()["enemyScale"]);
        let e = &scales[r.to_string()];
        // V3_1_1 removed both round speed bonuses, including in packs carrying older round tables.
        let round_speed_enabled = self.config["version"]["id"] != crate::Season::VERSION;
        let speed = if round_speed_enabled {
            num(&e["speed"], 1.).max(0.01)
        } else {
            1.
        };
        let mut scale = json!({"hpMul":num(&e["hp"],1.).max(0.01),"atkMul":num(&e["atk"],1.).max(0.),"speedMul":speed});
        if round_speed_enabled && num(&e["aspd"], 0.) != 0. {
            scale["aspdAdd"] = e["aspd"].clone();
        }
        let supply = num(&e["supplyHp"], 1.);
        if supply > 0. && supply != 1. {
            scale["supplyHpMul"] = json!(supply);
        }
        scale
    }
    pub fn enemy_scale(&self, r: i32) -> Value {
        self.base_enemy_scale(r)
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
    pub fn boss_overtime_after(&self) -> f64 {
        self.boss_overtime_after_real() * self.leader_time_scale()
    }
    pub fn boss_overtime_drain(&self) -> f64 {
        self.boss_overtime_drain_real() / self.leader_time_scale()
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
    /// The round's own field (ordinary, leader or hidden). Joint defence keeps its independent start.
    pub fn fight_flags(&self, round: i32) -> Value {
        let mut flags = self.dp();
        if self.fight_clocks() == FightClocks::Device {
            // Prespawn opening window (2.0 + 0.1 * round), then 0.5 s cost-unlock wait before wave start.
            let lead_in = 2.0 + 0.1 * f64::from(round.max(0)) + 0.5;
            flags["leadIn"] = json!(lead_in);
            flags["startOpCooldown"] = json!(lead_in + 0.2);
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
            if t.is_object() || t.is_array() { t.clone() } else { json!({"1":"act1autochess_escaped_single","2":"act1autochess_escaped_multi"}) }})
    }
    pub fn hidden_core(&self) -> Value {
        let h = &self.config["hiddenCore"];
        json!({"single":num(&h["single"],350.),"multi":num(&h["multi"],1200.),"minTeamLpExclusive":num(&h["minTeamLpExclusive"],1.),
            "difficulties": if h["difficulties"].is_array() { h["difficulties"].clone() } else { json!(["NORMAL","HARD","ABYSS"]) }})
    }
    pub fn regulation_bond_draw(&self) -> bool {
        self.config["version"]["rules"]["bondDraw"] == "regulation"
    }
    pub fn diy_bring_limits(&self) -> Option<BTreeMap<i32, i32>> {
        // DIY bring rules require the CUSTOM_CHECK entry step.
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
    pub fn custom_check_seconds(&self) -> f64 {
        self.custom_check_step()
            .map(|step| number(&step["time"]))
            .filter(|n| n.is_finite() && *n > 0.)
            .unwrap_or(30.)
    }
    pub fn bonds_exclude(&self, rec: &Value, off: &BTreeSet<&str>) -> bool {
        let bonds: Vec<_> = array(&rec["bonds"])
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let relevant = if self.regulation_bond_draw() {
            let cores: Vec<_> = bonds
                .iter()
                .copied()
                .filter(|id| self.bond(id).is_some_and(|b| truthy(&b["isCore"])))
                .collect();
            if cores.is_empty() { bonds } else { cores }
        } else {
            bonds
        };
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
        .filter_map(|(id, v)| {
            (self.boss(id).is_some() && number(v) > 0.).then(|| (id.as_str(), number(v)))
        })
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
    pub fn band_bond_ids(&self, id: &str) -> Vec<&str> {
        let listed = array(&self.band(id).unwrap_or(&Value::Null)["bondIds"]);
        self.bond_ids
            .iter()
            .filter(|id| listed.iter().any(|value| value == *id))
            .map(String::as_str)
            .collect()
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

// Key mapping a chess status to its stand-in record.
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
    // Strip potential-dependent bonuses according to account potential.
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
    // Compose active talent records for a loadout entry.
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

// Natural ASCII ordering for token IDs.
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

    // Season tables read under `clocks`, whatever SIMCORE_COMBAT_TIME_SCALE the test process runs under: a
    // uniform reading is asked for by the config key, the device's is checked only where the process plays it.
    fn clock_tables(version: &str, clocks: FightClocks) -> Option<Modes> {
        let rounds = json!({
            "2": {"combatTimeLimit": 45}, "6": {"combatTimeLimit": 70}, "7": {"combatTimeLimit": 85},
            "8": {"combatTimeLimit": 85, "levelMaxPlayTime": 85}, "13": {"combatTimeLimit": 115},
            "14": {"levelMaxPlayTime": 120, "isBoss": true}
        });
        let mut config = json!({"version": {"id": version}, "bossOvertimeAfter": 150,
            "bossOvertimeDrainPerSec": 1,
            "modes": {"mode_single_20": {"rounds": rounds}, (HARD): {"rounds": rounds}}});
        if let FightClocks::Uniform(scale) = clocks {
            config["combatTimeScale"] = json!(scale);
        }
        let modes = Modes::new(Arc::new(json!({"config": config})));
        (modes.fight_clocks() == Ok(clocks)).then_some(modes)
    }

    #[test]
    fn the_device_plays_ordinary_fights_at_double_speed_and_leader_rounds_at_one_and_a_half() {
        // Ordinary fights advance at 2.0x battle time per countdown second; leader rounds advance at 1.5x
        // (120 s countdown -> 180 battle seconds before draining 1 LP per real second).
        assert_eq!((COMBAT_TIME_SCALE, LEADER_TIME_SCALE), (2., 1.5));
        assert_eq!(FightClocks::Device.combat(), 2.);
        assert_eq!(FightClocks::Device.leader(), 1.5);
        assert_eq!(FightClocks::REFERENCE.combat(), 2.);
        assert_eq!(FightClocks::REFERENCE.leader(), 2.);
        let live = crate::Season::VERSION;
        for mode in ["mode_single_20", HARD] {
            if let Some(device) = clock_tables(live, FightClocks::Device) {
                let gd = device.get(mode, None).unwrap();
                assert_eq!(gd.fight_flags(8)["leadIn"], 3.3);
                assert!(
                    (gd.fight_flags(14)["startOpCooldown"].as_f64().unwrap() - 4.1).abs() < 1e-9
                );
                assert_eq!(gd.combat_time_limit(8), 170.);
                let after = gd.boss_level_time(14);
                assert_eq!(after, Some(120.));
                assert_eq!(gd.boss_overtime_start(14), 120.);
                assert_eq!(gd.boss_overtime_start(13), 150.);
                assert_eq!(gd.boss_overtime_due(181.4, after), 0.);
                assert_eq!(gd.boss_overtime_due(181.5, after), 1.);
                assert_eq!(gd.boss_overtime_due(213.5, after), 22.);
                assert!((gd.boss_overtime_drain() - (1. / 1.5)).abs() < 1e-12);
            }
            // The reference's reading stays available by the config key.
            let reference = clock_tables(live, FightClocks::REFERENCE).unwrap();
            let gd = reference.get(mode, None).unwrap();
            assert_eq!(gd.fight_flags(14), gd.dp());
            let after = gd.boss_level_time(14);
            assert_eq!(gd.combat_time_limit(8), 170.);
            assert_eq!(gd.boss_overtime_due(241.9, after), 0.);
            assert_eq!(gd.boss_overtime_due(244., after), 2.);
            assert_eq!(gd.boss_overtime_drain(), 0.5);
            assert_eq!(gd.boss_overtime_after(), 300.);
        }
    }

    #[test]
    fn device_clocks_replace_the_tables_only_in_the_device_reading() {
        // Round 7 uses a 70 s countdown instead of 85 s on 2.8.01 tables; co-op joint fights use
        // 40 / 60 / 80 s countdowns starting at rounds 1 / 3 / 6 under FightClocks::Device.
        let device = FightClocks::Device;
        assert_eq!(
            [(6, 70.), (7, 85.), (8, 85.)].map(|(r, listed)| device.round_clock(true, r, listed)),
            [70., 70., 85.]
        );
        // A table that already lists another figure for round 7 is not the one that was corrected.
        assert_eq!(device.round_clock(true, 7, 90.), 90.);
        // Earlier season tables are left as listed; the joint fight's clock (which no table lists) still
        // uses FightClocks::Device.
        assert_eq!(device.round_clock(false, 7, 85.), 85.);
        assert_eq!(
            [1, 2, 3, 5, 6, 13].map(|r| device.unite_time_limit(r, 999.)),
            [80., 80., 120., 120., 160., 160.]
        );
        // A uniform reading plays the tables as listed, the joint fight on its round's limit.
        for clocks in [FightClocks::REFERENCE, FightClocks::Uniform(1.)] {
            assert_eq!(clocks.round_clock(true, 7, 85.), 85.);
            assert_eq!(clocks.unite_time_limit(2, 90.), 90.);
        }
        // The same through a season's tables.
        let live = crate::Season::VERSION;
        if let Some(modes) = clock_tables(live, device) {
            let gd = modes.get(HARD, None).unwrap();
            assert_eq!(
                [6, 7, 8].map(|r| gd.combat_time_limit_real(r)),
                [70., 70., 85.]
            );
            assert_eq!(
                [6, 7, 8].map(|r| gd.combat_time_limit(r)),
                [140., 140., 170.]
            );
            assert_eq!(gd.unite_time_limit(2, gd.combat_time_limit(2)), 80.);
            let earlier = clock_tables("act3autochess@V3_1", device).unwrap();
            assert_eq!(earlier.get(HARD, None).unwrap().combat_time_limit(7), 170.);
        }
        let gd = clock_tables(live, FightClocks::REFERENCE)
            .unwrap()
            .get(HARD, None)
            .unwrap();
        assert_eq!(gd.combat_time_limit(7), 170.);
        assert_eq!(gd.unite_time_limit(2, gd.combat_time_limit(2)), 90.);
    }

    #[test]
    fn a_uniform_reading_comes_from_the_config_then_the_environment() {
        assert_eq!(parse_combat_time_scale("2"), Ok(2.));
        assert_eq!(parse_combat_time_scale(" 1.0 "), Ok(1.));
        for bad in ["", "2x", "0", "-1", "nan", "inf"] {
            let error = parse_combat_time_scale(bad).unwrap_err();
            assert!(
                error.contains(COMBAT_TIME_SCALE_ENV) && error.contains(&format!("{bad:?}")),
                "{error}"
            );
        }
        // A config key wins over whatever the process runs at, and a season plays one reading.
        assert_eq!(
            FightClocks::of(&json!({"combatTimeScale": 3})),
            FightClocks::Uniform(3.)
        );
        let mixed = Modes::new(Arc::new(json!({"config": {"combatTimeScale": 1,
            "modes": {(HARD): {"combatTimeScale": 2}, (NORMAL): {"combatTimeScale": 1}}}})));
        assert!(mixed.fight_clocks().unwrap_err().contains(HARD));
        assert_eq!(
            mixed.get(HARD, None).unwrap().fight_clocks(),
            FightClocks::Uniform(2.)
        );
        // A mode's key against a season that names none is refused too, unless the process plays that factor.
        let lone = Modes::new(Arc::new(
            json!({"config": {"modes": {(HARD): {"combatTimeScale": 7}}}}),
        ));
        assert!(lone.fight_clocks().unwrap_err().contains(HARD));
    }

    #[test]
    fn repeated_modes_share_indexes_and_mixes_only_override_scales() {
        let raw = Arc::new(json!({"config":{"modes":{
            "mode_multi_normal":{"enemyScale":{"1":{"hp":1}}},
            "mode_multi_hard":{"enemyScale":{"1":{"hp":4}}}
        }},"bosses":{"b":{"bloodByMode":{"mode_multi_normal":100,"mode_multi_hard":400}}}}));
        let modes = Modes::new(raw.clone());
        let fixed = modes.get("mode_multi_hard", None).unwrap();
        let max = modes.get("mode_multi_hard", Some(1.)).unwrap();
        let mixed = modes.get("mode_multi_hard", Some(0.5)).unwrap();
        let low = modes.get("mode_multi_normal", None).unwrap();
        assert!(!Arc::ptr_eq(&fixed, &max));
        assert!(Arc::ptr_eq(&fixed.base, &max.base));
        assert!(Arc::ptr_eq(&fixed.base, &mixed.base));
        assert!(Arc::ptr_eq(&fixed.tables, &low.tables));
        assert!(std::ptr::eq(mixed.raw(), raw.as_ref()));
        assert_eq!(mixed.enemy_scale(1)["hpMul"], 2.);
        assert_eq!(mixed.boss_pool_hp("b", Some(1.)), 200.);
        assert_eq!(fixed.enemy_scale(1)["hpMul"], 4.);
        assert!(modes.get("unknown", None).is_err());
        assert!(modes.get("mode_multi_normal", Some(0.5)).is_err());
        let weak = Arc::downgrade(&mixed);
        drop(mixed);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn regulation_update_removes_round_speed_bonuses_in_solo_coop_and_mixed_modes() {
        let row = json!({"3": {"hp": 4, "atk": 3, "speed": 1.3, "aspd": 10, "aspdAdd": 15, "supplyHp": 2}});
        for (version, speed, aspd) in [
            ("act3autochess@V3_1", 1.3, Some(10)),
            (crate::Season::VERSION, 1., None),
        ] {
            let modes = Modes::new(Arc::new(
                json!({"config":{"version":{"id":version},"modes":{
                    (HARD): {"enemyScale":row}, (ABYSS): {"enemyScale":row}, "mode_single_20":{"enemyScale":row}
                }}}),
            ));
            for (mode, mix) in [("mode_single_20", None), (ABYSS, None), (HARD, Some(1.5))] {
                let scale = modes.get(mode, mix).unwrap().enemy_scale(3);
                assert_eq!(scale["speedMul"], speed);
                assert_eq!(scale["aspdAdd"].as_i64(), aspd);
                assert_eq!(scale["hpMul"], 4.);
                assert_eq!(scale["atkMul"], 3.);
                assert_eq!(scale["supplyHpMul"], 2.);
            }
        }
    }

    #[test]
    fn difficulty_curriculum_preserves_legacy_values_and_reaches_abyss() {
        let modes = Modes::new(Arc::new(json!({
            "config": {"modes": {
                (NORMAL): {"enemyScale": {"1": {"hp": 1, "atk": 1, "speed": 1, "supplyHp": 1}}},
                (HARD): {"enemyScale": {"1": {"hp": 4, "atk": 9, "speed": 2, "supplyHp": 4}}},
                (ABYSS): {
                    "difficulty": "ABYSS",
                    "enemyScale": {"1": {"hp": 10, "atk": 13, "speed": 3, "supplyHp": 5}},
                    "bossHpScale": {"coop": 2}
                }
            }},
            "bosses": {"b": {"bloodByMode": {(NORMAL): 100, (HARD): 400, (ABYSS): 1000}}}
        })));
        for (mix, mode, hp, atk, speed, supply, blood, pool) in [
            (0., HARD, 1., 1., 2., None, 100., 100.),
            (0.5, HARD, 2., 3., 2., Some(2.), 200., 200.),
            (1., HARD, 4., 9., 2., Some(4.), 400., 400.),
            (1.5, ABYSS, 7., 11., 2.5, Some(5.), 700., 1400.),
            (2., ABYSS, 10., 13., 3., Some(5.), 1000., 2000.),
        ] {
            let gd = modes.get(HARD, Some(mix)).unwrap();
            let scale = gd.enemy_scale(1);
            assert_eq!(gd.mode_id(), mode, "mix {mix}");
            assert_eq!(scale["hpMul"], hp, "mix {mix}");
            assert_eq!(scale["atkMul"], atk, "mix {mix}");
            assert_eq!(scale["speedMul"], speed, "mix {mix}");
            assert_eq!(scale["supplyHpMul"].as_f64(), supply, "mix {mix}");
            assert_eq!(
                gd.mixed
                    .as_ref()
                    .map_or_else(|| gd.boss_base_hp("b"), |m| m.boss_hp["b"]),
                blood,
                "mix {mix}"
            );
            assert_eq!(gd.boss_pool_hp("b", Some(1.)), pool, "mix {mix}");
        }
        let end = modes.get(HARD, Some(2.)).unwrap();
        let fixed = modes.get(ABYSS, None).unwrap();
        assert!(Arc::ptr_eq(&end.base, &fixed.base));
        assert!(end.mixed.is_none());
        assert!(modes.get(HARD, Some(2.001)).is_err());
    }

    #[test]
    fn solo_scale_fits_levels_9_to_20_and_skips_pre_fitted_tables() {
        let stale = json!({"1": {"hp": 1., "atk": 1., "speed": 1.}});
        let raw = json!({"config": {
            "version": {"id": crate::Season::VERSION},
            "modes": {
                (FUNNY):  {"enemyScale": {"1": {"hp": 1., "atk": 1., "speed": 1.}}},
                (NORMAL): {"enemyScale": {"1": {"hp": 4., "atk": 2., "speed": 1.}}},
                (HARD):   {"enemyScale": {"1": {"hp": 16., "atk": 4., "speed": 1.}}},
                (ABYSS):  {"enemyScale": {"1": {"hp": 25., "atk": 5., "speed": 1.}}},
                "mode_single_8":  {"enemyScale": stale},
                "mode_single_9":  {"enemyScale": stale},
                "mode_single_14": {"enemyScale": stale},
                "mode_single_15": {"enemyScale": stale},
                "mode_single_16": {"enemyScale": stale},
                "mode_single_17": {"enemyScale": stale},
                "mode_single_18": {"enemyScale": stale},
                "mode_single_19": {"enemyScale": stale},
                "mode_single_20": {"enemyScale": stale}
            }
        }});
        // Solo 1..=8 are never synthesized, even with positive shift.
        assert!(fit_solo_enemy_scale_with(&raw, "mode_single_8", None).is_none());
        assert!(fit_solo_enemy_scale_with(&raw, "mode_single_8", Some(Some(1.))).is_none());
        // Explicit shipped override disables synthesis.
        assert!(fit_solo_enemy_scale_with(&raw, "mode_single_17", Some(None)).is_none());
        // Anchor endpoints: solo 9 -> FUNNY, solo 14 -> NORMAL, solo 20 -> HARD (intensity 19)
        assert_eq!(
            fit_solo_enemy_scale_with(&raw, "mode_single_9", None).unwrap()["1"]["hp"],
            1.
        );
        assert_eq!(
            fit_solo_enemy_scale_with(&raw, "mode_single_14", None).unwrap()["1"]["hp"],
            4.
        );
        assert_eq!(
            fit_solo_enemy_scale_with(&raw, "mode_single_20", None).unwrap()["1"]["hp"],
            16.
        );
        // Midpoint between NORMAL (13) and HARD (19): solo 17 -> intensity 16 (share 0.5) => sqrt(4*16)=8
        assert_eq!(
            fit_solo_enemy_scale_with(&raw, "mode_single_17", None).unwrap()["1"]["hp"],
            8.
        );

        // If any row in 15..=20 has been updated, shipped tables pass through unchanged.
        let mut prefitted = raw.clone();
        prefitted["config"]["modes"]["mode_single_17"]["enemyScale"]["1"]["hp"] = json!(99.);
        assert!(fit_solo_enemy_scale_with(&prefitted, "mode_single_17", None).is_none());
    }
}
