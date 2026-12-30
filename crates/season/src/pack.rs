//! A versioned season pack, and the battle input resolved from it.
use crate::{
    field::{effect_kits, FieldRows, UnitRow},
    spec_check::{self, BattleInput},
};
use foldhash::fast::RandomState;
use serde_json::{Map, Value, json};
use simcore_model::{
    combat::TriggerCondition,
    grid::FieldRect,
    json::list,
    route::RouteRow,
    wave_content::{EnemyTable, attack_timing_record},
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, RwLock},
};

fn field<'a>(v: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter()
        .map(|k| &v[k])
        .find(|x| !x.is_null())
        .unwrap_or(&Value::Null)
}
/// An object from already built values, keys in the order given.
fn object<const N: usize>(entries: [(&str, Value); N]) -> Value {
    Value::Object(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}
/// The season's battle definitions, immutable. Units and map areas are resolved on first use and shared by every fight.
pub struct Pack {
    table: Value,
    definitions: Vec<Arc<Value>>,
    enemies: Arc<EnemyTable>,
    effects: Arc<Value>,
    effect_kits: Arc<Vec<u64>>,
    boss_branches: HashMap<String, Arc<Value>>,
    stages: StageRows,
    units: RwLock<HashMap<UnitKey, Arc<UnitRow>, RandomState>>,
}

/// The rows of each map area fought on so far. They hold nothing of the fight itself.
type StageRows = RwLock<HashMap<(String, FieldRect), Arc<Value>>>;

/// The address of the loadout record in the immutable pack, the cultivation level and, for a DIY slot, the slot's.
type UnitKey = (usize, Option<u64>, Option<usize>);

fn address(record: &Value) -> usize {
    std::ptr::from_ref(record).addr()
}

/// Table, field, validity check and name of a required timing record.
type Timing = (&'static str, &'static str, fn(&Value) -> bool, &'static str);

fn filled(v: &Value, usable: fn(&Value) -> bool) -> bool {
    v.as_array().is_some_and(|items| items.iter().any(usable))
}

fn layered(entry: &Value) -> bool {
    entry["attribute"].is_string()
        && entry["layer"].is_string()
        && (entry["key"].is_string() || entry["value"].is_number())
}

const REQUIRED_TIMINGS: [Timing; 8] = [
    (
        "defs",
        "/attackWindup/default",
        |v| attack_timing_record(v).is_some(),
        "attack wind-up",
    ),
    (
        "defs",
        "/skill/trigger/conditions",
        |v| {
            filled(v, |c| {
                c.as_str().and_then(TriggerCondition::from_data).is_some()
            })
        },
        "skill cast conditions",
    ),
    (
        "defs",
        "/attackWindup/default/projectile",
        |v| v.is_string(),
        "projectile",
    ),
    (
        "defs",
        "/attackWindup/default/group",
        |v| *v == 1,
        "attack group",
    ),
    (
        "defs",
        "/skill/beginAnim",
        |v| v.as_f64().is_some_and(|seconds| seconds > 0.),
        "skill opening",
    ),
    (
        "defs",
        "/skill/layers",
        |v| filled(v, |e| e["component"].is_string() && layered(e)),
        "skill layer",
    ),
    (
        "defs",
        "/passiveLayers",
        |v| filled(v, |e| e["part"].is_string() && layered(e)),
        "talent layer",
    ),
    (
        "wave",
        "/attackTiming",
        |v| attack_timing_record(v).is_some(),
        "enemy attack timing",
    ),
];

/// An operator's or a summon's definition records its default attack and, for an operator, the attack during its
/// skill. A null record means that nothing attacks then, so a missing one is an error.
fn check_attack_records(d: &Value) -> Result<(), String> {
    timing::check_supplied(d)?;
    let Some(unit) = d["charId"]
        .as_str()
        .filter(|id| id.starts_with("char_") || id.starts_with("token_"))
    else {
        return Ok(());
    };
    let skill = d["skill"]["id"].as_str().filter(|_| unit.starts_with("char_"));
    let windup = &d["attackWindup"];
    let missing = if windup.get("default").is_none() {
        "the default attack"
    } else if let Some(id) = skill.filter(|id| windup["skills"].get(*id).is_none()) {
        id
    } else {
        return Ok(());
    };
    Err(format!(
        "no attack record for {missing} of {unit}: this data package is damaged or older than the program"
    ))
}

fn lacks(table: &Value, (rows, path, usable, _): &Timing) -> bool {
    let has = |row: &Value| row.pointer(path).is_some_and(usable);
    match &table[*rows] {
        Value::Array(rows) => !rows.iter().any(has),
        rows => !rows.as_object().is_some_and(|rows| rows.values().any(has)),
    }
}

fn check_timings(table: &Value) -> Result<(), String> {
    match REQUIRED_TIMINGS.iter().find(|t| lacks(table, t)) {
        Some((_, path, _, what)) => Err(format!(
            "no usable {what} records ({path}). Use data pack r8."
        )),
        None => list(&table["defs"]).iter().try_for_each(check_attack_records),
    }
}

impl Pack {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let p: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if p["format"] != 2
            || !p["version"].is_string()
            || !p["defs"].is_array()
            || !p["stages"].is_object()
            || !p["effect"].is_object()
        {
            return Err("invalid season pack".into());
        }
        check_enemy_stats(&p)?;
        check_identities(&p)?;
        check_timings(&p)?;
        Ok(Self::from_table(p))
    }
    fn from_table(mut table: Value) -> Self {
        let mut take = |key: &str| table.get_mut(key).map_or(Value::Null, Value::take);
        let definitions = match take("defs") {
            Value::Array(rows) => rows.into_iter().map(Arc::new).collect(),
            _ => Vec::new(),
        };
        let boss_branches = match take("bossBranches") {
            Value::Object(rows) => rows.into_iter().map(|(id, v)| (id, Arc::new(v))).collect(),
            _ => HashMap::new(),
        };
        let effects = take("effect");
        Self {
            definitions,
            effect_kits: Arc::new(effect_kits(&effects)),
            effects: Arc::new(effects),
            enemies: Arc::new(EnemyTable::new(take("wave"))),
            boss_branches,
            stages: Default::default(),
            units: Default::default(),
            table,
        }
    }
    /// What the leader of a wave template brings later: `{branch: [[{enemyKey, route, ..}]]}`.
    pub fn boss_branches(&self, wave: &str) -> Option<&Value> {
        self.boss_branches.get(wave).map(Arc::as_ref)
    }
    /// Refuse a pack from a different table export, even when the version strings match.
    pub(super) fn check_tables(&self, raw: &Value) -> Result<(), String> {
        if self.version() != raw["config"]["version"]["id"] {
            return Err(format!(
                "pack version {} differs from tables {}",
                self.version(),
                raw["config"]["version"]["id"]
            ));
        }
        if self.definitions.is_empty()
            || self.effects.as_object().is_none_or(Map::is_empty)
        {
            return Err("empty definitions or effects".into());
        }
        let ids = |rows: &Value| -> BTreeSet<String> {
            let rows = rows.as_object().into_iter().flatten();
            rows.filter(|(_, v)| !v.is_null()).map(|(id, _)| id.clone()).collect()
        };
        let branches = self.boss_branches.iter().filter(|(_, v)| !v.is_null());
        for (table, key, rows) in [
            ("chess", "units", ids(&self.table["units"])),
            ("enemies", "wave", ids(self.enemies.records())),
            ("stages", "stages", ids(&self.table["stages"])),
            ("tokens", "tokenDefaults", ids(&self.table["tokenDefaults"])),
            ("waves", "bossBranches", branches.map(|(id, _)| id.clone()).collect()),
        ] {
            let catalog = raw[table]
                .as_object()
                .ok_or_else(|| format!("missing {table}.json"))?;
            if let Some(id) = catalog.keys().find(|id| !rows.contains(*id)) {
                return Err(format!("pack.{key} missing {id} from {table}.json"));
            }
            if let Some(id) = rows.iter().find(|id| !catalog.contains_key(*id)) {
                return Err(format!("pack.{key} has unknown {id} for {table}.json"));
            }
        }
        let gear = self.effects["equipment"].as_object().into_iter().flatten();
        if let Some((id, _)) = gear
            .into_iter()
            .find(|(_, row)| !row["isGolden"].is_boolean())
        {
            return Err(format!("pack.effect.equipment has no isGolden for {id}. Use data pack r8."));
        }
        Ok(())
    }

    pub(super) fn check_waves(&self, raw: &Value) -> Result<(), String> {
        const BEAST: &str = "enemy_2124_dyjsfg";
        for (id, wave) in raw["waves"].as_object().into_iter().flatten() {
            let branches = |rows: &Value| {
                rows.as_object().into_iter().flatten()
                    .flat_map(|(_, groups)| list(groups)).flat_map(list)
                    .any(|spawn| spawn["key"] == BEAST || spawn["enemyKey"] == BEAST)
            };
            let uses_beast = list(&wave["spawns"]).iter().any(|spawn| spawn["key"] == BEAST)
                || branches(&wave["branches"])
                || self.boss_branches(id).is_some_and(branches);
            let volume = &wave["overrides"][BEAST]["stats"]["blockCnt"];
            if uses_beast && !volume.as_f64().is_some_and(|x| x >= 0. && x.fract() == 0.) {
                return Err(format!(
                    "waves.json: {id}.overrides.{BEAST}.stats.blockCnt: expected a nonnegative integer, got {volume}"
                ));
            }
        }
        Ok(())
    }

    pub fn enemies(&self) -> &EnemyTable {
        &self.enemies
    }
    pub fn version(&self) -> &str {
        self.table["version"].as_str().expect("validated pack version")
    }
    pub fn effects(&self) -> &Value {
        &self.effects
    }
    pub fn shared_effects(&self) -> &Arc<Value> {
        &self.effects
    }
    fn diy_row(&self, unit: &Value, group: &str) -> Result<&Value, String> {
        let pick = &unit["diy"];
        let character = pick["charId"].as_str().ok_or("missing DIY character")?;
        let entry = &self.table["diy"][group][character];
        if !entry.is_object() {
            return Err(format!("unavailable DIY character {character} for {group}"));
        }
        let id = unit["chessId"].as_str().unwrap();
        let invalid = |field: &str, value: &Value, choices: &Value| {
            let keys = choices.as_object().into_iter().flat_map(|m| m.keys());
            let allowed = if field.ends_with("skillIndex") {
                let mut indices: Vec<_> = keys.filter_map(|key| key.parse::<u64>().ok()).collect();
                indices.sort_unstable();
                format!("{indices:?}")
            } else {
                format!("{:?}", keys.collect::<Vec<_>>())
            };
            format!("invalid {field} {value} for {id} ({character}): expected one of {allowed}")
        };
        let locked = entry["lockedSkill"].as_u64();
        let choices = &entry["choices"];
        let valid_skill =
            |&s: &u64| locked.is_none_or(|n| n == s) && choices[s.to_string()].is_object();
        let skill = if pick["skillIndex"].is_null() {
            locked
        } else {
            pick["skillIndex"].as_u64()
        }
        .filter(valid_skill)
        .ok_or_else(|| invalid("diy.skillIndex", &pick["skillIndex"], choices))?;
        let modules = &choices[skill.to_string()];
        let locked_module = entry["lockedModule"].as_str();
        let valid_module =
            |&m: &&str| locked_module.is_none_or(|v| v == m) && modules[m].is_array();
        let module = if pick["uniEquipId"].is_null() {
            Some(locked_module.unwrap_or("none"))
        } else {
            pick["uniEquipId"].as_str()
        }
        .filter(valid_module)
        .ok_or_else(|| invalid("diy.uniEquipId", &pick["uniEquipId"], modules))?;
        // The inner choice selects the loadout. Explicit outer choices must also be valid.
        if !unit["skillIndex"].is_null()
            && unit["skillIndex"].as_u64().filter(valid_skill).is_none()
        {
            return Err(invalid("skillIndex", &unit["skillIndex"], choices));
        }
        if !unit["moduleId"].is_null() && unit["moduleId"].as_str().filter(valid_module).is_none() {
            return Err(invalid("moduleId", &unit["moduleId"], modules));
        }
        let potentials = &modules[module];
        let potential = if locked.is_some() || unit["standIn"] == true {
            6
        } else {
            unit["potential"].as_u64().unwrap_or(6)
        };
        let slot = if locked.is_some() {
            0
        } else {
            (potential - 1) as usize
        };
        potentials
            .get(slot)
            .filter(|row| row.is_object())
            .ok_or_else(|| {
                format!("unavailable DIY selection {character} skill {skill} module {module}")
            })
    }
    fn row(&self, u: &Value) -> Result<&Value, String> {
        let id = u["chessId"].as_str().ok_or("missing chess id")?;
        if !u["potential"].is_null() && !matches!(u["potential"].as_u64(), Some(1..=6)) {
            return Err(format!("invalid potential {} for {id}: expected integer 1..=6", u["potential"]));
        }
        let table = &self.table["units"][id];
        let index = |key: &str, default: &str, field: &str| {
            let selection = u.get(field).filter(|v| !v.is_null()).or_else(|| table.get(default))
                .ok_or_else(|| format!("missing {default} for {id}"))?;
            list(&table[key])
                .iter()
                .position(|x| x == selection)
                .ok_or_else(|| format!("invalid {field} {selection} for {id}: expected one of {}", table[key]))
        };
        if u["diy"].is_object() {
            let group = table["diyGroup"]
                .as_str()
                .ok_or_else(|| format!("not a packed DIY slot {id}"))?;
            return self.diy_row(u, group);
        }
        if u["standIn"] == true {
            if !u["skillIndex"].is_null() {
                index("skills", "defaultSkill", "skillIndex")?;
            }
            if !u["moduleId"].is_null() {
                index("modules", "defaultModule", "moduleId")?;
            }
            match table.get("standIn") {
                Some(row) if row.is_object() => return Ok(row),
                Some(Value::Null) => {} // no stand-in: the normal body is used
                _ => return Err(format!("unavailable stand-in table {id}")),
            }
        }
        let skill = index("skills", "defaultSkill", "skillIndex")?;
        let module = index("modules", "defaultModule", "moduleId")?;
        let pot = if u["standIn"] == true {
            6
        } else {
            u["potential"].as_u64().unwrap_or(6) as usize
        };
        let n = (skill * list(&table["modules"]).len() + module) * 6 + pot - 1;
        table["rows"]
            .get(n)
            .filter(|r| r.is_object())
            .ok_or_else(|| format!("missing unit {id}"))
    }
    fn definition(&self, index: &Value) -> Result<&Arc<Value>, String> {
        index
            .as_u64()
            .and_then(|n| self.definitions.get(n as usize))
            .ok_or_else(|| "missing packed definition".into())
    }

    fn shared_row(
        &self,
        key: UnitKey,
        make: impl FnOnce() -> Result<UnitRow, String>,
    ) -> Result<Arc<UnitRow>, String> {
        if let Some(row) = self.units.read().unwrap().get(&key) {
            return Ok(row.clone());
        }
        let row = Arc::new(make()?);
        Ok(self.units.write().unwrap().entry(key).or_insert(row).clone())
    }

    /// A summon's row, from an index field of the pack.
    fn token_row(&self, index: &Value) -> Result<Arc<UnitRow>, String> {
        let definition = self.definition(index)?;
        self.shared_row((address(definition), None, None), || {
            Ok(UnitRow::new(definition.clone()))
        })
    }

    /// The loadout a chess piece's input selects.
    pub fn chess_row(&self, input: &Value) -> Result<Arc<UnitRow>, String> {
        let loadout = self.row(input)?;
        let level = match input.get("cultivate") {
            Some(value) if !value.is_null() && loadout["noCultivate"] != true => {
                let id = input["chessId"].as_str().unwrap();
                let n = value.as_u64().filter(|&n| n <= 3)
                    .ok_or_else(|| format!("invalid cultivate {value} for {id}: expected integer 0..=3"))?;
                let row = &self.table["cultivate"][n as usize];
                for field in ["hp", "atk", "def"] {
                    if !row[field].as_f64().is_some_and(|v| v > 0.) {
                        return Err(format!("pack.cultivate[{n}].{field} for {id}: expected a positive multiplier"));
                    }
                }
                Some(n)
            }
            _ => None,
        };
        let slot = if input["diy"].is_object() {
            let id = input["chessId"].as_str().ok_or("missing DIY slot id")?;
            Some((id, &self.table["units"][id]))
        } else {
            None
        };
        let key = (address(loadout), level, slot.map(|(_, template)| address(template)));
        self.shared_row(key, || {
            let mut definition = self.definition(&loadout["index"])?.clone();
            if let Some((id, _)) = slot {
                let d = Arc::make_mut(&mut definition);
                d["id"] = json!(id);
            }
            let cultivate = level
                .map_or(Value::Null, |n| self.table["cultivate"][n as usize].clone());
            let summons = loadout["summons"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, index)| !index.is_null())
                .map(|(id, index)| Ok((id.clone(), self.token_row(index)?)))
                .collect::<Result<_, String>>()?;
            Ok(UnitRow::with_loadout(definition, cultivate, summons))
        })
    }

    /// The rows of one field as one JSON object, to record or edit (`FieldRows::from_value` reads it back).
    pub fn resolve(&self, spec: &Value) -> Result<Value, String> {
        let input = spec_check::decode(spec)?;
        let rows = self.resolve_input(&input)?;
        Ok(rows.to_value(self.wave_enemies(&input)))
    }

    pub fn resolve_input(&self, input: &BattleInput) -> Result<FieldRows, String> {
        if input.version() != self.version() {
            return Err(format!(
                "battle version {} differs from pack {}",
                input.version(),
                self.version()
            ));
        }
        if let Some(id) = input
            .spawns()
            .iter()
            .filter_map(|s| s["enemyKey"].as_str())
            .find(|id| !self.enemies.records()[*id].is_object())
        {
            return Err(format!("missing enemy {id}"));
        }
        let mut units = Vec::with_capacity(input.players().len());
        let mut bench = Vec::with_capacity(input.players().len());
        for (index, player) in input.players().iter().enumerate() {
            let context = |err| spec_check::seat_error(player, index, err);
            units.push(self.board_rows(player).map_err(context)?);
            bench.push(
                list(&player["bench"])
                    .iter()
                    .map(|u| self.chess_row(u))
                    .collect::<Result<_, _>>()
                    .map_err(context)?,
            );
        }
        Ok(FieldRows {
            stage: self.stage(input)?,
            routes: input.routes().iter().map(RouteRow::from_record).collect(),
            units,
            bench,
            enemies: self.enemies.clone(),
            boss_branches: input
                .wave_id()
                .and_then(|id| self.boss_branches.get(id).cloned())
                .unwrap_or_default(),
            explicit_routes: input
                .spawns()
                .iter()
                .map(|s| {
                    let route = &s["route"];
                    route.is_object().then(|| RouteRow::from_record(route))
                })
                .collect(),
            effect_kits: self.effect_kits.clone(),
        })
    }

    fn stage(&self, spec: &BattleInput) -> Result<Arc<Value>, String> {
        let area = (spec.stage_id().to_owned(), spec.rect());
        if let Some(rows) = self.stages.read().unwrap().get(&area) {
            return Ok(rows.clone());
        }
        let rows = Arc::new(self.stage_rows(spec)?);
        self.stages.write().unwrap().insert(area, rows.clone());
        Ok(rows)
    }

    fn stage_rows(&self, spec: &BattleInput) -> Result<Value, String> {
        let p = &self.table;
        let stage = &p["stages"][spec.stage_id()];
        if list(&stage["cells"]).len() != 399 || list(&stage["keys"]).len() != 399 {
            return Err(format!("invalid packed stage {}", spec.stage_id()));
        }
        let unique = |key: &str, keep_null: bool| {
            let mut values = Vec::new();
            for (i, x) in list(&stage[key]).iter().enumerate() {
                if spec.rect().contains(i as i64 / 21, i as i64 % 21)
                    && (keep_null || !x.is_null())
                    && !values.contains(x)
                {
                    values.push(x.clone());
                }
            }
            if key != "tileTerrain" {
                values.sort_by(|a, b| {
                    a.as_str()
                        .unwrap_or("null")
                        .cmp(b.as_str().unwrap_or("null"))
                });
            }
            values
        };
        let mut devices = stage["devices"].clone();
        for d in devices.as_array_mut().ok_or("invalid packed devices")? {
            d["inRect"] = json!(spec.rect().contains(
                d["row"].as_i64().ok_or("device row")?,
                d["col"].as_i64().ok_or("device col")?
            ));
            d["reach"] = json!(list(&d["raw"]["rangeTiles"]).iter().any(|t| {
                let (r, c) = if t.is_array() {
                    (&t[0], &t[1])
                } else {
                    (&t["row"], &t["col"])
                };
                r.as_i64()
                    .zip(c.as_i64())
                    .is_some_and(|(r, c)| spec.rect().contains(r, c))
            }));
        }
        // Keep slot identity after clearing permissions: air-slot selection also considers unbuildable cells.
        let prep_slots: Vec<_> = list(&stage["keys"])
            .iter()
            .enumerate()
            .filter(|(_, k)| simcore_model::grid::prep_slot(k.as_str()))
            .map(|(i, _)| i)
            .collect();
        let mut cells = stage["cells"].clone();
        for &i in &prep_slots {
            let bits = cells[i]
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .ok_or("invalid prep slot cell")?;
            cells[i] = json!(bits & !(4 | 16 | 64));
        }
        // Every stage of this season steers ground enemies; the pack only lists exceptions.
        let steering = stage
            .get("steeringEnabled")
            .cloned()
            .unwrap_or(Value::Bool(true));
        Ok(object([
            ("steeringEnabled", steering),
            ("bottomUp", p["bottomUp"].clone()),
            ("mapChars", stage["mapChars"].clone()),
            ("cells", cells),
            ("prepSlots", json!(prep_slots)),
            ("tileTerrain", stage["tileTerrain"].clone()),
            ("stageSpecial", stage["stageSpecial"].clone()),
            ("terrain", Value::Array(unique("tileTerrain", false))),
            ("tileKeys", Value::Array(unique("keys", true))),
            ("tileSpecial", Value::Array(unique("special", false))),
            ("tileSpecialByCell", stage["special"].clone()),
            ("bossPortalPickup", stage["bossPortalPickup"].clone()),
            ("devices", devices),
        ]))
    }

    fn board_rows(&self, player: &Value) -> Result<Vec<Arc<UnitRow>>, String> {
        let units = list(&player["units"]);
        units
            .iter()
            .map(|u| {
                if u["kind"] != "token" {
                    return self.chess_row(u);
                }
                let id = field(u, &["tokenId", "chessId"])
                    .as_str()
                    .ok_or("missing token id")?;
                let owner = units.iter().find(|v| {
                    !u["ownerUid"].is_null() && v["uid"] == u["ownerUid"] && v["kind"] == "chess"
                });
                self.token_row(match owner {
                    Some(owner) => self.row(owner)?["summons"]
                        .get(id)
                        .ok_or_else(|| format!("unavailable token loadout {id}"))?,
                    None => &self.table["tokenDefaults"][id],
                })
            })
            .collect()
    }

    /// The enemies a field can meet: its spawns, its leader's branches and everything they split into.
    fn wave_enemies(&self, spec: &BattleInput) -> Map<String, Value> {
        let enemies = self.enemies.records();
        let mut found = Map::new();
        let mut pending: BTreeSet<&str> = spec
            .spawns()
            .iter()
            .filter_map(|s| s["enemyKey"].as_str())
            .collect();
        let branches = spec.wave_id().and_then(|id| self.boss_branches.get(id));
        for (_, phases) in branches.and_then(|v| v.as_object()).into_iter().flatten() {
            for phase in list(phases) {
                pending.extend(
                    list(phase)
                        .iter()
                        .filter_map(|spawn| spawn["enemyKey"].as_str()),
                );
            }
        }
        while let Some(id) = pending.pop_first() {
            if found.contains_key(id) || !enemies[id].is_object() {
                continue;
            }
            found.insert(id.into(), enemies[id].clone());
            let overrides = &spec.enemy_overrides()[id]["talents"]["bbStr"];
            let ability = &enemies[id]["ability"];
            let named = |field: &Value| field.as_str().and_then(|field| overrides[field].as_str());
            pending.extend(list(&ability["spawnKeys"]).iter().filter_map(Value::as_str));
            pending.extend(named(&ability["childOverride"]).or_else(|| ability["child"].as_str()));
            for option in list(&ability["childOptions"]) {
                pending.extend(named(&option["override"]).or_else(|| option["key"].as_str()));
            }
            for key in ["DeadSpawn.enemy_key", "deathrattle.enemy_key"] {
                pending.extend(
                    overrides[key]
                        .as_str()
                        .or_else(|| self.table["children"][id][key].as_str()),
                );
            }
        }
        found
    }
}

fn check_enemy_stats(p: &Value) -> Result<(), String> {
    for (id, row) in p["wave"].as_object().into_iter().flatten() {
        if row["ability"].is_null()
            && matches!(list(&row["hooks"]), [hook] if hook == id)
        {
            continue;
        }
        if row["maxHp"].as_f64().is_some_and(|hp| hp <= 0.) {
            return Err(format!(
                "pack.wave.{id}.maxHp: expected a positive number, got {}",
                row["maxHp"]
            ));
        }
        if !row["attackTiming"].is_null() {
            timing::record(&row["attackTiming"])
                .map_err(|e| format!("pack.wave.{id}.attackTiming: {e}"))?;
        }
        for field in [
            "maxHp", "atk", "def", "res", "aspd", "bat", "rangeRadius", "moveSpeed",
            "massLevel", "lpr", "tauntLevel", "epResistance", "epDamageResistance", "hpRecoveryPerSec",
        ] {
            if row[field].as_f64().is_none() {
                return Err(format!("pack.wave.{id}.{field}: expected a number"));
            }
        }
    }
    Ok(())
}

fn check_identities(p: &Value) -> Result<(), String> {
    for (index, d) in list(&p["defs"]).iter().enumerate() {
        if d["charId"].as_str().is_none_or(|id| id.trim().is_empty()) {
            return Err(format!(
                "pack.defs[{index}] ({}).charId: expected a nonempty string",
                d["id"]
            ));
        }
    }
    Ok(())
}

mod timing;

#[cfg(test)]
mod tests {
    use super::*;
    use simcore_model::grid::Grid;

    #[test]
    fn beast_block_volume_accepts_nonnegative_integral_values() {
        let pack = Pack::from_table(json!({"version":"test","defs":[{}],"effect":{"a":{}},
            "units":{},"wave":{},"stages":{},"tokenDefaults":{},"bossBranches":{"level":{}}}));
        let beast = "enemy_2124_dyjsfg";
        let mut raw = json!({"config":{"version":{"id":"test"}},"chess":{},"enemies":{},
            "stages":{},"tokens":{},"waves":{"level":{"spawns":[{"key":beast}]}}});
        for (n, valid) in [
            (json!(2.0), true),
            (json!(-1), false),
            (json!(0), true),
            (json!(999), true),
            (json!(0.5), false),
            (json!("2"), false),
        ] {
            raw["waves"]["level"]["overrides"][beast]["stats"]["blockCnt"] = n.clone();
            assert_eq!(pack.check_waves(&raw).is_ok(), valid, "{n}");
        }
    }

    #[test]
    fn missing_wave_override_names_the_wave_file() {
        let pack = Pack::from_table(json!({"version":"test","defs":[{}],"effect":{"a":{}},
            "units":{},"wave":{},"stages":{},"tokenDefaults":{},"bossBranches":{"level":{}}}));
        let raw = json!({"config":{"version":{"id":"test"}},"chess":{},"enemies":{},
            "stages":{},"tokens":{},"waves":{"level":{"spawns":[{"key":"enemy_2124_dyjsfg"}]}}});
        let err = pack.check_waves(&raw).unwrap_err();
        assert!(
            err.contains("waves.json") && err.contains("level") && !err.contains("battle.json"),
            "{err}"
        );
    }

    #[test]
    fn field_selection_errors_name_the_seat_and_numeric_choices() {
        let pack = Pack::from_table(json!({"version":"test","units":{"slot":{"diyGroup":"g"},
            "normal":{"skills":[1,0],"modules":[null]}},
            "diy":{"g":{"char_a":{"choices":{"0":{},"1":{},"2":{}}}}}}));
        let mut spec = json!({"kind":"normal","version":"test","seed":1,"stageId":"test",
            "rect":{"r0":9,"r1":12,"c0":0,"c1":10},"players":[{"playerId":"p","seat":2}]});
        for field in ["units", "bench"] {
            spec["players"][0][field] =
                json!([{"kind":"chess","chessId":"normal","skillIndex":99}]);
            let u = &mut spec["players"][0][field][0];
            if field == "bench" {
                u["idx"] = json!(0);
            } else {
                u["row"] = json!(9);
                u["col"] = json!(1);
            }
            let err = pack.resolve(&spec).unwrap_err();
            assert!(
                err.contains("seat 2") && err.contains("skillIndex"),
                "{err}"
            );
            let u = &mut spec["players"][0][field][0];
            u["chessId"] = json!("slot");
            u["skillIndex"] = Value::Null;
            for bad in [json!(9), json!("2")] {
                spec["players"][0][field][0]["diy"] = json!({"charId":"char_a","skillIndex":bad});
                let err = pack.resolve(&spec).unwrap_err();
                assert!(
                    err.contains("seat 2") && err.contains("diy.skillIndex"),
                    "{err}"
                );
                if bad == 9 {
                    assert!(err.contains("[0, 1, 2]"), "{err}");
                }
            }
            spec["players"][0][field] = json!([]);
        }
    }

    #[test]
    fn alternate_loadouts_check_explicit_outer_choices_before_reusing_rows() {
        let pack = Pack::from_table(json!({"defs":[{"charId":"char_a"}],"units":{
            "stand":{"skills":[2,0],"modules":[null],"standIn":{"index":0}},
            "slot":{"skills":[null],"modules":[null],"diyGroup":"g"}},
            "diy":{"g":{"char_a":{"choices":{"2":{"none":[{"index":0}]}}}}}}));
        for mut unit in [
            json!({"chessId":"stand","standIn":true}),
            json!({"chessId":"slot","potential":1,"diy":{"charId":"char_a","skillIndex":2}}),
        ] {
            let row = pack.chess_row(&unit).unwrap();
            unit["skillIndex"] = json!(2);
            if unit["diy"].is_object() {
                unit["moduleId"] = json!("none");
            }
            assert!(Arc::ptr_eq(&row, &pack.chess_row(&unit).unwrap()));
            unit["skillIndex"] = Value::Null;
            unit["moduleId"] = Value::Null;
            assert!(Arc::ptr_eq(&row, &pack.chess_row(&unit).unwrap()));
            for (key, bad) in [("skillIndex", json!(999)), ("moduleId", json!("missing"))] {
                let mut invalid = unit.clone();
                invalid[key] = bad;
                let err = pack.chess_row(&invalid).unwrap_err();
                assert!(
                    err.contains(key) && err.contains(unit["chessId"].as_str().unwrap()),
                    "{err}"
                );
            }
        }
    }

    #[test]
    fn enemy_health_must_be_positive_in_pack_and_overrides() {
        let id = "enemy_1043_zomsbr";
        let mut data = json!({"version":"test","format":2,"defs":[],"stages":{},"effect":{},
            "wave":{id:enemy_stats()}});
        let mut spec = json!({"kind":"normal","seed":1,"stageId":"test",
            "rect":{"r0":9,"r1":12,"c0":0,"c1":10},"players":[{"playerId":"p"}]});
        for hp in [-1, 0, 1] {
            data["wave"][id]["maxHp"] = json!(hp);
            let load = check_enemy_stats(&data);
            for key in ["maxHp", "hp"] {
                spec["enemyOverrides"][id]["stats"] = json!({key:hp});
                for result in [load.clone(), spec_check::decode(&spec).map(drop)] {
                    assert_eq!(result.is_ok(), hp > 0, "{key}={hp}: {result:?}");
                    if let Err(err) = result {
                        assert!(err.contains(id), "{err}");
                    }
                }
            }
        }
    }

    #[test]
    fn optional_timing_fields_accept_numbers_and_nullable_events() {
        let mut d = json!({"id":"chess_x","charId":"char_a","skill":{"id":"s"}});
        let t = json!({"T":1,"wait":0,"mas":1});
        for event in [Value::Null, json!(0.8)] {
            d["attackWindup"] = json!({"default":t,"skills":{"s":t}});
            d["attackWindup"]["skills"]["s"]["event"] = event;
            check_attack_records(&d).unwrap();
        }
        for (key, bad) in [
            ("event", json!("bad")),
            ("timeMode", json!("1")),
            ("s", json!(false)),
            ("preDelay", json!([])),
            ("select", json!("1")),
            ("followEvents", json!(["x"])),
            ("back", json!({"T":1,"event":"bad"})),
            ("loop", json!({"T":1,"begin":0})),
            ("modeVolley", json!({"mode":1,"triggerDelta":0.1})),
        ] {
            d["attackWindup"] = json!({"default":t,"skills":{"s":t}});
            d["attackWindup"]["skills"]["s"][key] = bad;
            let err = check_attack_records(&d).unwrap_err();
            assert!(err.contains(key) && err.contains("chess_x"), "{err}");
        }
    }

    #[test]
    fn each_definition_needs_a_nonempty_identity() {
        let mut p =
            json!({"format":2,"version":"test","defs":[{"id":"chess_x"}],"stages":{},"effect":{}});
        let load = check_identities;
        for id in [None, Some(json!("")), Some(json!(42)), Some(Value::Null)] {
            if let Some(v) = id {
                p["defs"][0]["charId"] = v;
            }
            let err = load(&p).unwrap_err();
            assert!(
                err.contains("defs[0]") && err.contains("chess_x") && err.contains("charId"),
                "{err}"
            );
        }
        p["defs"][0]["charId"] = json!("enemy_9012_acloon");
        load(&p).unwrap();
    }

    #[test]
    fn supplied_enemy_timing_must_be_complete() {
        for id in ["enemy_1043_zomsbr", "enemy_1500_skulsr"] {
            let mut data = json!({"version":"test","format":2,"defs":[],"stages":{},"effect":{},
                "wave":{id:enemy_stats()}});
            let load = check_enemy_stats;
            load(&data).unwrap();
            for timing in [Value::Null, json!({"T":1,"wait":0,"mas":1})] {
                data["wave"][id]["attackTiming"] = timing;
                load(&data).unwrap();
            }
            for timing in [
                json!({"wait":1,"mas":1}),
                json!("default"),
                json!({"T":0,"wait":0,"mas":1}),
            ] {
                data["wave"][id]["attackTiming"] = timing;
                let err = load(&data).unwrap_err();
                assert!(err.contains(id) && err.contains("attackTiming"), "{err}");
            }
        }
    }

    #[test]
    fn nested_attacks_and_modes_require_complete_records() {
        let t = json!({"T":1,"wait":0,"mas":1});
        let unit = json!({"id":"chess_x","charId":"char_a","skill":{"id":"s"},"attackWindup":{"default":t,"skills":{"s":t}}});
        for part in ["combat", "double", "owner", "melee", "heal"] {
            for bad in [json!({"wait":1,"mas":1}), json!(1)] {
                let mut d = unit.clone();
                d["attackWindup"] = json!({"default":t,"skills":{"s":t}});
                let attack = if matches!(part, "owner" | "heal") {
                    &mut d["attackWindup"]["skills"]["s"]
                } else {
                    &mut d["attackWindup"]["default"]
                };
                attack[part] = bad;
                let err = check_attack_records(&d).unwrap_err();
                assert!(err.contains("chess_x") && err.contains(part), "{err}");
            }
        }
        for bad in [json!([]), json!({"bad":t}), json!({"2":{"T":1}})] {
            let mut d = unit.clone();
            d["attackWindup"]["modes"] = bad;
            assert!(check_attack_records(&d).unwrap_err().contains("modes"));
        }
        let mut d = unit;
        d["attackWindup"]["modes"]["2"] = t;
        d["attackWindup"]["modes"]["2"]["combat"] = json!({"T":1,"mas":1});
        let err = check_attack_records(&d).unwrap_err();
        assert!(
            err.contains("modes.2") && err.contains("combat") && err.contains("wait"),
            "{err}"
        );
    }

    #[test]
    fn skill_attacks_accept_null_default_or_a_complete_timing() {
        let complete = json!({"T":1.2,"wait":0,"mas":2});
        let check = |timing: Value| {
            check_attack_records(&json!({
                "id":"chess_x","charId":"char_a","skill":{"id":"skchr_branch_2"},
                "attackWindup":{"default":complete,"skills":{"skchr_branch_2":timing}}
            }))
        };
        for valid in [Value::Null, json!("default"), complete.clone()] {
            check(valid).unwrap();
        }
        for key in ["T", "wait", "mas"] {
            let mut broken = complete.clone();
            broken.as_object_mut().unwrap().remove(key);
            let err = check(broken).unwrap_err();
            assert!(err.contains("chess_x") && err.contains("skchr_branch_2") && err.contains(key), "{err}");
        }
        for bad in [json!("other"), json!(42), json!({"T":1,"wait":2,"mas":1})] {
            assert!(check(bad).is_err());
        }
    }

    fn enemy_stats() -> Value {
        json!({"maxHp":2500,"atk":100,"def":0,"res":0,"aspd":100,"bat":2,
            "rangeRadius":0,"moveSpeed":1,"massLevel":1,"lpr":1,"tauntLevel":0,
            "epResistance":0,"epDamageResistance":0,"hpRecoveryPerSec":0})
    }

    #[test]
    fn rejection_markers_survive_with_or_without_enemy_stats() {
        for id in ["enemy_2016_csphtm", "enemy_2017_csphts", "enemy_2123_dyjsww"] {
            for mut row in [json!({}), enemy_stats()] {
                row["hooks"] = json!([id]);
                let data = json!({"version":"test","format":2,"defs":[],"stages":{},"effect":{},
                    "wave":{id:row}});
                check_enemy_stats(&data).unwrap();
                let pack = Pack::from_table(data);
                let err = pack.enemies().enemy(id, &Value::Null, &Value::Null, |_, _, _| None).unwrap_err();
                assert_eq!(err, format!("unsupported enemy hook {id}"));
            }
        }
    }

    #[test]
    fn enemy_base_stats_must_be_numeric_before_loading() {
        let enemy = enemy_stats();
        let load = |row: Value| {
            let data = json!({"version":"test","format":2,"defs":[],"stages":{},"effect":{},
                "wave":{"enemy_1043_zomsbr":row}});
            check_enemy_stats(&data)
        };
        load(enemy.clone()).unwrap();
        assert!(load(json!({"hooks":["enemy_1043_zomsbr"],"ability":{"key":"enemy_1043_zomsbr"}})).is_err());
        for key in enemy.as_object().unwrap().keys() {
            let mut broken = enemy.clone();
            broken.as_object_mut().unwrap().remove(key);
            let err = load(broken.clone()).unwrap_err();
            assert!(err.contains("enemy_1043_zomsbr") && err.contains(key), "{err}");
            broken[key] = json!("2000");
            assert!(load(broken).is_err());
        }
    }

    #[test]
    fn cultivation_is_checked_before_reusing_a_loadout() {
        let mut table = json!({"defs":[{}],"units":{"x":{"skills":[0],"defaultSkill":0,
            "modules":[null],"defaultModule":null,"rows":[{"index":0}]}}});
        let input = json!({"chessId":"x","potential":1});
        let mut unit = input.clone();
        unit["cultivate"] = json!(3);
        let missing = Pack::from_table(table.clone());
        let default = missing.chess_row(&input).unwrap();
        let null = missing.chess_row(&json!({"chessId":"x","potential":1,"cultivate":null})).unwrap();
        assert!(Arc::ptr_eq(&default, &null));
        let err = missing.chess_row(&unit).unwrap_err();
        assert!(err.contains("cultivate") && err.contains("x") && err.contains("3"), "{err}");
        table["cultivate"] = json!(vec![json!({"atk":1,"def":1,"hp":1}); 5]);
        let pack = Pack::from_table(table.clone());
        pack.chess_row(&unit).unwrap();
        for bad in [json!(-1), json!(4), json!("3"), json!(1.5)] {
            let mut invalid = unit.clone();
            invalid["cultivate"] = bad;
            assert!(pack.chess_row(&invalid).is_err());
        }
        for key in ["hp", "atk", "def"] {
            let mut t = table.clone();
            t["cultivate"][3][key] = json!(0);
            assert!(Pack::from_table(t).chess_row(&unit).unwrap_err().contains(key));
        }
        table["units"]["x"]["rows"][0]["noCultivate"] = json!(true);
        table["cultivate"] = Value::Null;
        unit["cultivate"] = json!("unused");
        Pack::from_table(table).chess_row(&unit).unwrap();
    }

    #[test]
    fn each_wave_using_the_beast_needs_its_own_block_volume() {
        let pack = Pack::from_table(json!({"version":"test","defs":[{}],"effect":{"a":{}},
            "units":{},"wave":{},"stages":{},"tokenDefaults":{},
            "bossBranches":{"normal":{},"solo":{},"other":{}}}));
        let beast = "enemy_2124_dyjsfg";
        let spawn = json!({"key":beast});
        let mut raw = json!({"config":{"version":{"id":"test"}},"chess":{},"enemies":{},
            "stages":{},"tokens":{},"waves":{"normal":{"spawns":[spawn]},"solo":{"spawns":[spawn]},
            "other":{"spawns":[{"key":"enemy_other"}]}}});
        raw["waves"]["normal"]["overrides"][beast]["stats"]["blockCnt"] = json!(2);
        let err = pack.check_waves(&raw).unwrap_err();
        assert!(err.contains("solo") && err.contains(beast) && err.contains("blockCnt"), "{err}");
        raw["waves"]["solo"] = json!({"branches":{"phase":[[spawn]]}});
        assert!(pack.check_waves(&raw).is_err());
        raw["waves"]["solo"]["overrides"][beast]["stats"]["blockCnt"] = json!(2);
        pack.check_waves(&raw).unwrap();
    }

    #[test]
    fn null_and_omitted_selections_use_the_same_defaults() {
        let pack = Pack::from_table(json!({"units":{"x":{"skills":[1,0],"defaultSkill":1,
            "modules":["a","b"],"defaultModule":"a","rows":(0..24).map(|i| json!({"index":i})).collect::<Vec<_>>()}}}));
        let mut u = json!({"chessId":"x"});
        assert_eq!(pack.row(&u).unwrap()["index"], 5);
        u["skillIndex"] = Value::Null;
        u["moduleId"] = Value::Null;
        assert_eq!(pack.row(&u).unwrap()["index"], 5);
        u["skillIndex"] = json!(0);
        assert_eq!(pack.row(&u).unwrap()["index"], 17);
        u["moduleId"] = json!("b");
        assert_eq!(pack.row(&u).unwrap()["index"], 23);
        for (key, values) in [
            ("skillIndex", vec![json!(9), json!(-1), json!("error")]),
            ("moduleId", vec![json!("missing"), json!(1)]),
        ] {
            for bad in values {
                let mut bad_unit = u.clone();
                bad_unit[key] = bad;
                let err = pack.row(&bad_unit).unwrap_err();
                let choices = if key == "skillIndex" { "[1,0]" } else { r#"["a","b"]"# };
                assert!(err.contains("x") && err.contains(key) && err.contains(choices)
                    && err.contains(&bad_unit[key].to_string()), "{err}");
            }
        }
    }

    #[test]
    fn every_unit_needs_an_attack_record_for_its_default_mode_and_its_skill() {
        let check = |unit: &str, skill: Value, windup: Value| {
            check_attack_records(&json!({"charId": unit, "skill": {"id": skill}, "attackWindup": windup}))
        };
        let records = json!({"default": {"T": 1, "wait": 0, "mas": 1}, "skills": {"s1": "default", "s2": null}});
        check("char_a", json!("s1"), records.clone()).unwrap();
        check("char_a", json!("s2"), records.clone()).unwrap();
        assert!(check("char_a", json!("s3"), records).unwrap_err().contains("s3 of char_a"));
        assert!(check("char_a", Value::Null, Value::Null).unwrap_err().contains("char_a"));
        // a summon has the attack of its own mode only
        check("token_b", json!("sktok_b"), json!({"default": null})).unwrap();
        assert!(check("token_b", Value::Null, json!({})).is_err());
        check("trap_d", Value::Null, Value::Null).unwrap();
    }

    #[test]
    fn rejects_mismatched_tables_and_invalid_loadouts() {
        let table = json!({
            "version": "test", "effect":{"a":{}},
            "defs": [{
                "attackWindup": {"default": {"T": 1, "wait": 0, "mas": 1}},
                "skill": {"trigger": {"conditions": ["ALWAYS"]}}
            }], "units":{"x":{}},
            "wave":{}, "stages":{}, "tokenDefaults":{}, "bossBranches":{}
        });
        let mut pack = Pack::from_table(table.clone());
        let tables = json!({
            "config":{"version":{"id":"test"}}, "chess":{"x":{}}, "enemies":{},
            "stages":{}, "tokens":{}, "waves":{}
        });
        pack.check_tables(&tables).unwrap();
        assert!(check_timings(&table).unwrap_err().contains("projectile"));
        // A value of the wrong shape counts as missing, like the value itself.
        for (path, broken, what) in [
            ("/attackWindup", Value::Null, "wind-up"),
            ("/attackWindup/default", json!({}), "wind-up"),
            ("/skill/trigger/conditions", json!(false), "cast conditions"),
            ("/skill/trigger/conditions", json!([]), "cast conditions"),
        ] {
            let mut bad = table.clone();
            *bad["defs"][0].pointer_mut(path).unwrap() = broken;
            assert!(check_timings(&bad).unwrap_err().contains(what), "{path}");
        }
        let gaps_with = |group: Value, begin: Value, layers: Value, passive: Value, enemy: Value| {
            let mut data = table.clone();
            if group == 1 {
                data["defs"][0]["attackWindup"]["default"]["projectile"] = json!("bolt");
            }
            data["defs"][0]["attackWindup"]["default"]["group"] = group;
            data["defs"][0]["skill"]["beginAnim"] = begin;
            data["defs"][0]["skill"]["layers"] = layers;
            data["defs"][0]["passiveLayers"] = passive;
            data["wave"]["e"] = json!({"attackTiming": enemy});
            REQUIRED_TIMINGS.iter().filter(|t| lacks(&data, t)).count()
        };
        let layer =
            json!([{"attribute":"ATK","layer":"ADDITION","key":"atk","component":"A","part":"1"}]);
        assert_eq!(
            gaps_with(
                json!(1),
                json!(0.5),
                layer.clone(),
                layer,
                json!({"T":1,"wait":0,"mas":1})
            ),
            0
        );
        assert_eq!(
            gaps_with(json!(0), json!({}), json!([{}]), json!(true), json!({})),
            6
        );
        pack.table["units"]["x"] = Value::Null;
        assert!(
            pack.check_tables(&tables)
                .unwrap_err()
                .contains("missing x")
        );
        pack.table["units"]["x"] = json!({});
        pack.effects = Arc::new(json!({"equipment": {"gear": {"isGolden": false}, "bare": {}}}));
        assert!(pack.check_tables(&tables).unwrap_err().contains("isGolden for bare"));
        pack.table["version"] = json!("wrong");
        assert!(pack.check_tables(&tables).unwrap_err().contains("version"));
        for n in [0, 7] {
            let unit = json!({"chessId":"x","potential":n});
            assert!(pack.chess_row(&unit).unwrap_err().contains("potential"));
        }
    }

    #[test]
    fn non_combat_bench_and_bag_tiles_cannot_be_deployed_or_summoned_on() {
        let mut raw_cells = vec![json!(128); 399];
        let mut keys = vec![json!("tile_forbidden"); 399];
        // Row 0 col 5: tile_achand (raw pack bitmask 208 = FLY|buildable|can_stand_ranged)
        raw_cells[5] = json!(208);
        keys[5] = json!("tile_achand");
        // Row 1 col 5: tile_acbag (raw pack bitmask 208)
        raw_cells[21 + 5] = json!(208);
        keys[21 + 5] = json!("tile_acbag");
        // Row 3 col 5: real ranged high ground tile_wall (208)
        raw_cells[3 * 21 + 5] = json!(208);
        keys[3 * 21 + 5] = json!("tile_wall");

        let pack = Pack::from_table(json!({
            "version": "act3autochess@V3_1_1",
            "stages": {
                "test_m06": {
                    "cells": raw_cells,
                    "keys": keys,
                    "special": vec![Value::Null; 399],
                    "tileTerrain": vec![Value::Null; 399],
                    "stageSpecial": {},
                    "mapChars": [],
                    "devices": [],
                    "bossPortalPickup": false
                }
            },
            "bottomUp": {},
            "effects": {},
            "unit": {},
            "token": {},
            "wave": {},
            "bossBranches": {},
            "children": {}
        }));
        let spec_val = json!({
            "version": "act3autochess@V3_1_1",
            "kind": "boss",
            "seed": 1,
            "stageId": "test_m06",
            "rect": {"r0": 0, "r1": 5, "c0": 0, "c1": 20},
            "boss": {"poolHp": 1000, "poolMax": 1000},
            "players": [{"playerId": "p0", "units": []}],
            "spawns": [],
            "routes": []
        });
        let spec = spec_check::decode(&spec_val).expect("decode spec");
        let stage = pack.stage_rows(&spec).expect("resolve stage");
        assert_eq!(stage["cells"][5], 128);
        assert_eq!(stage["cells"][26], 128);
        assert_eq!(stage["cells"][68], 208);
        let grid = Grid::for_stage(spec.rect(), &stage).expect("build grid");

        // Off-board bench/equipment slots refuse deployment & summons, while staying fly-passable.
        for p in [(0, 5), (1, 5)] {
            assert!(!grid.combat_tile(p));
            assert!(!grid.buildable(p), "tile {p:?} must not be buildable");
            assert!(
                !grid.can_stand_ranged(p),
                "tile {p:?} must not allow ranged/all summons"
            );
            assert!(!grid.can_stand(p), "tile {p:?} must not allow melee");
            assert!(grid.fly_passable(p), "tile {p:?} remains fly-passable");
        }
        // Genuine high-ground tile_wall remains deployable for ranged/summons.
        assert!(grid.buildable((3, 5)));
        assert!(grid.can_stand_ranged((3, 5)));
    }
}
