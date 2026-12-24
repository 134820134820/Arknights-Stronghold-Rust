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
/// An object from already built values, keys in the order given. `json!` would serialize each value into a second
/// copy and drop the first; the rows resolved here are whole unit and stage definitions.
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

/// Timing records of `battle.json`: where they sit, whether the battle can use a value found there, and
/// what goes wrong without them.
type Timing = (&'static str, &'static str, fn(&Value) -> bool, &'static str);

fn filled(v: &Value, usable: fn(&Value) -> bool) -> bool {
    v.as_array().is_some_and(|items| items.iter().any(usable))
}

fn layered(entry: &Value) -> bool {
    entry["attribute"].is_string()
        && entry["layer"].is_string()
        && (entry["key"].is_string() || entry["value"].is_number())
}

/// Battles fail or play out completely differently without these.
const REQUIRED_TIMINGS: [Timing; 2] = [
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
];

/// Battles still run without these, with the stated error.
const OPTIONAL_TIMINGS: [Timing; 4] = [
    (
        "defs",
        "/skill/beginAnim",
        |v| v.as_f64().is_some_and(|seconds| seconds > 0.),
        "skills start without their opening animation, so their first hit comes early",
    ),
    (
        "defs",
        "/skill/layers",
        |v| filled(v, |e| e["component"].is_string() && layered(e)),
        "skill bonuses all use the default stacking layer of their attribute",
    ),
    (
        "defs",
        "/passiveLayers",
        |v| filled(v, |e| e["part"].is_string() && layered(e)),
        "talent bonuses all use the default stacking layer of their attribute",
    ),
    (
        "wave",
        "/attackTiming",
        |v| attack_timing_record(v).is_some(),
        "enemy wind-ups are estimated from the length of their attack animation, so their hits land at other times",
    ),
];

/// An operator's or a summon's definition records its default attack and, for an operator, the attack during its
/// skill. A null record means that nothing attacks then, so a missing one is an error.
fn check_attack_records(d: &Value) -> Result<(), String> {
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
            "no usable {what} records ({path}): this data package is damaged or older than the program"
        )),
        None => list(&table["defs"]).iter().try_for_each(check_attack_records),
    }
}

/// One line per optional kind of timing record a package was built without.
fn gaps(table: &Value) -> Vec<String> {
    OPTIONAL_TIMINGS
        .iter()
        .filter(|t| lacks(table, t))
        .map(|(_, path, _, effect)| format!("no usable {path} records: {effect}"))
        .collect()
}

impl Pack {
    /// Read `battle.json`. Records a battle cannot do without are an error; missing optional ones are
    /// reported on standard error.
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
        check_timings(&p)?;
        for gap in gaps(&p) {
            eprintln!("warning: battle.json: {gap}");
        }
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
    /// The special mark of each tile of a map, row by row over the whole board: `start`, `end`, `telin`, `telout`, ..
    pub fn stage_marks(&self, stage: &str) -> &Value {
        &self.table["stages"][stage]["special"]
    }

    /// Matching version strings alone do not catch a pack from a different table export.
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
        let locked = entry["lockedSkill"].as_u64();
        let selected = pick["skillIndex"].as_u64();
        let skill = selected
            .or(locked)
            .ok_or_else(|| format!("missing DIY skill for {character}"))?;
        let explicit_module = pick["uniEquipId"].as_str();
        let locked_module = entry["lockedModule"].as_str();
        let module = explicit_module.or(locked_module).unwrap_or("none");
        if locked.is_some_and(|s| s != skill) || locked_module.is_some_and(|m| m != module) {
            return Err(format!("locked DIY selection for {character}"));
        }
        let potentials = &entry["choices"][skill.to_string()][module];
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
            return Err(format!("invalid potential for {id}: expected 1..=6"));
        }
        let table = &self.table["units"][id];
        if u["diy"].is_object() {
            let group = table["diyGroup"]
                .as_str()
                .ok_or_else(|| format!("not a packed DIY slot {id}"))?;
            return self.diy_row(u, group);
        }
        if u["standIn"] == true {
            match table.get("standIn") {
                Some(row) if row.is_object() => return Ok(row),
                Some(Value::Null) => {} // no stand-in: the normal body is used
                _ => return Err(format!("unavailable stand-in table {id}")),
            }
        }
        let index = |key, default, selection: &Value| {
            list(&table[key])
                .iter()
                .position(|x| x == selection && !x.is_null())
                .or_else(|| list(&table[key]).iter().position(|x| x == &table[default]))
                .ok_or_else(|| format!("missing loadout {id}"))
        };
        let skill = index("skills", "defaultSkill", &u["skillIndex"])?;
        let module = index("modules", "defaultModule", &u["moduleId"])?;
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
        let level = input["cultivate"]
            .as_u64()
            .filter(|_| loadout["noCultivate"] != true);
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
                .and_then(|n| self.table["cultivate"].get(n as usize))
                .cloned()
                .unwrap_or_default();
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
        for player in input.players() {
            units.push(self.board_rows(player)?);
            bench.push(
                list(&player["bench"])
                    .iter()
                    .map(|u| self.chess_row(u))
                    .collect::<Result<_, _>>()?,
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
        let inputs = || {
            list(&player["units"])
                .iter()
                .chain(list(&player["commandReserves"]))
        };
        inputs()
            .map(|u| {
                if u["kind"] != "token" {
                    return self.chess_row(u);
                }
                let id = field(u, &["tokenId", "chessId"])
                    .as_str()
                    .ok_or("missing token id")?;
                let owner = inputs().find(|v| {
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

#[cfg(test)]
mod tests {
    use super::*;
    use simcore_model::grid::Grid;

    #[test]
    fn every_unit_needs_an_attack_record_for_its_default_mode_and_its_skill() {
        let check = |unit: &str, skill: Value, windup: Value| {
            check_attack_records(&json!({"charId": unit, "skill": {"id": skill}, "attackWindup": windup}))
        };
        let records = json!({"default": {"T": 1}, "skills": {"s1": "default", "s2": null}});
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
        check_timings(&table).unwrap();
        assert_eq!(gaps(&table).len(), OPTIONAL_TIMINGS.len());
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
        let gaps_with = |begin: Value, layers: Value, passive: Value, enemy: Value| {
            let mut data = table.clone();
            data["defs"][0]["skill"]["beginAnim"] = begin;
            data["defs"][0]["skill"]["layers"] = layers;
            data["defs"][0]["passiveLayers"] = passive;
            data["wave"]["e"] = json!({"attackTiming": enemy});
            gaps(&data).len()
        };
        let layer =
            json!([{"attribute":"ATK","layer":"ADDITION","key":"atk","component":"A","part":"1"}]);
        assert_eq!(
            gaps_with(
                json!(0.5),
                layer.clone(),
                layer,
                json!({"T":1,"wait":0,"mas":1})
            ),
            0
        );
        assert_eq!(
            gaps_with(json!({}), json!([{}]), json!(true), json!({})),
            OPTIONAL_TIMINGS.len()
        );
        pack.table["units"]["x"] = Value::Null;
        assert!(
            pack.check_tables(&tables)
                .unwrap_err()
                .contains("missing x")
        );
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
