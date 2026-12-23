//! A versioned season pack, and the battle input resolved from it.
use crate::spec_check::{self, BattleInput};
use serde_json::{Map, Value, json};
use simcore_model::combat::TriggerCondition;
use simcore_model::json::{list, number as finite_number};
use simcore_model::wave_content::attack_timing_record;
use std::collections::BTreeSet;

fn field<'a>(v: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter()
        .map(|k| &v[k])
        .find(|x| !x.is_null())
        .unwrap_or(&Value::Null)
}
fn number(v: &Value) -> Value {
    let n = finite_number(v).unwrap_or(0.);
    if n.fract() == 0. && n.abs() <= 9_007_199_254_740_991. {
        json!(n as i64)
    } else {
        json!(n)
    }
}
fn pair(v: &Value) -> Value {
    if v.is_array() {
        json!([number(&v[0]), number(&v[1])])
    } else if v.is_object() {
        json!([
            number(field(v, &["row", "r"])),
            number(field(v, &["col", "c"]))
        ])
    } else {
        Value::Null
    }
}
fn route(v: &Value) -> Value {
    if v.is_null() {
        return Value::Null;
    }
    let fly = field(v, &["motion", "m"])
        .as_str()
        .unwrap_or("")
        .to_ascii_uppercase()
        .starts_with('F');
    let steps = list(&v["steps"]);
    let checkpoints = if steps.is_empty() {
        list(field(v, &["checkpoints", "cp"]))
    } else {
        steps
    };
    let mut out = Vec::new();
    let mut hidden = false;
    for cp in checkpoints {
        let (kind, pos, time) = if !steps.is_empty() {
            (
                field(cp, &["t", "type"]),
                pair(field(cp, &["p", "pos"])),
                number(field(cp, &["s", "time"])),
            )
        } else if cp.is_array() && cp[0].is_number() {
            (&Value::Null, pair(cp), json!(0))
        } else if cp.is_array() {
            (
                &cp[0],
                json!([number(&cp[1]), number(&cp[2])]),
                number(&cp[3]),
            )
        } else if cp.is_object() {
            (
                &cp["type"],
                pair(if !field(cp, &["pos", "position"]).is_null() {
                    field(cp, &["pos", "position"])
                } else {
                    cp
                }),
                number(field(cp, &["time", "t"])),
            )
        } else {
            continue;
        };
        let name = kind.as_str().unwrap_or("MOVE").to_ascii_uppercase();
        let kind = ["DISAPPEAR", "APPEAR", "WAIT"]
            .into_iter()
            .find(|k| name.contains(k))
            .unwrap_or("MOVE");
        let pos = if pos.is_null() { json!([0, 0]) } else { pos };
        if hidden && kind == "MOVE" {
            out.push(json!({"type":"APPEAR","pos":pos,"time":0}));
        }
        if kind != "WAIT" {
            hidden = kind == "DISAPPEAR";
        }
        let mut checkpoint = json!({"type":kind,"pos":pos,"time":time});
        if kind == "MOVE" {
            for key in ["reachOffset", "reachDistance", "alwaysCheckCurrentPoint"] {
                if let Some(value) = cp.get(key) {
                    checkpoint[key] = value.clone();
                }
            }
        }
        out.push(checkpoint);
    }
    object([
        ("motion", json!(if fly { "FLY" } else { "WALK" })),
        ("start", pair(field(v, &["start", "s", "startPosition"]))),
        ("end", pair(field(v, &["end", "e", "endPosition"]))),
        ("checkpoints", Value::Array(out)),
        ("endOffset", v["endOffset"].clone()),
        ("cursorOffset", v["cursorOffset"].clone()),
        ("visitEveryCheckPoint", v["visitEveryCheckPoint"].clone()),
        (
            "alwaysCheckCurrentPoint",
            v["alwaysCheckCurrentPoint"].clone(),
        ),
    ])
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
fn nested(rows: Vec<Vec<Value>>) -> Value {
    Value::Array(rows.into_iter().map(Value::Array).collect())
}

pub struct Pack(Value);

pub struct PackedField {
    stage: Value,
    roster: Value,
    wave: Value,
}

impl PackedField {
    pub fn rows(&self) -> spec_check::FieldData<'_> {
        spec_check::FieldData {
            stage: &self.stage,
            roster: &self.roster,
            wave: &self.wave,
        }
    }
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
        let pack = Self(p);
        pack.check_timings()?;
        for gap in pack.gaps() {
            eprintln!("warning: battle.json: {gap}");
        }
        Ok(pack)
    }

    fn check_timings(&self) -> Result<(), String> {
        match REQUIRED_TIMINGS.iter().find(|t| self.lacks(t)) {
            Some((_, path, _, what)) => Err(format!(
                "no usable {what} records ({path}): this data package is damaged or older than the program"
            )),
            None => Ok(()),
        }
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
        if self.0["defs"].as_array().is_none_or(Vec::is_empty)
            || self.0["effect"].as_object().is_none_or(Map::is_empty)
        {
            return Err("empty definitions or effects".into());
        }
        for (table, key) in [
            ("chess", "units"),
            ("enemies", "wave"),
            ("stages", "stages"),
            ("tokens", "tokenDefaults"),
            ("waves", "bossBranches"),
        ] {
            let rows = self.0[key]
                .as_object()
                .ok_or_else(|| format!("missing pack.{key}"))?;
            let catalog = raw[table]
                .as_object()
                .ok_or_else(|| format!("missing {table}.json"))?;
            if let Some(id) = catalog
                .keys()
                .find(|id| rows.get(*id).is_none_or(Value::is_null))
            {
                return Err(format!("pack.{key} missing {id} from {table}.json"));
            }
            if let Some(id) = rows.keys().find(|id| !catalog.contains_key(*id)) {
                return Err(format!("pack.{key} has unknown {id} for {table}.json"));
            }
        }
        Ok(())
    }

    /// One line per optional kind of timing record this pack was built without.
    fn gaps(&self) -> Vec<String> {
        OPTIONAL_TIMINGS
            .iter()
            .filter(|t| self.lacks(t))
            .map(|(_, path, _, effect)| format!("no usable {path} records: {effect}"))
            .collect()
    }

    fn lacks(&self, (table, path, usable, _): &Timing) -> bool {
        let has = |row: &Value| row.pointer(path).is_some_and(usable);
        match &self.0[*table] {
            Value::Array(rows) => !rows.iter().any(has),
            rows => !rows.as_object().is_some_and(|rows| rows.values().any(has)),
        }
    }

    pub fn version(&self) -> &str {
        self.0["version"].as_str().expect("validated pack version")
    }
    pub fn effects(&self) -> &Value {
        &self.0["effect"]
    }
    fn diy_row(&self, unit: &Value, group: &str) -> Result<&Value, String> {
        let pick = &unit["diy"];
        let character = pick["charId"].as_str().ok_or("missing DIY character")?;
        let entry = &self.0["diy"][group][character];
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
        let table = &self.0["units"][id];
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
    fn definition(&self, index: &Value) -> Result<Value, String> {
        index
            .as_u64()
            .and_then(|n| self.0["defs"].get(n as usize))
            .cloned()
            .ok_or_else(|| "missing packed definition".into())
    }

    pub fn chess_data(&self, input: &Value) -> Result<(Value, Value), String> {
        let loadout = self.row(input)?;
        let cultivate = if loadout["noCultivate"] == true {
            None
        } else {
            input["cultivate"]
                .as_u64()
                .and_then(|n| self.0["cultivate"].get(n as usize))
        };
        let mut definition = self.definition(&loadout["index"])?;
        if input["diy"].is_object() {
            let id = input["chessId"].as_str().ok_or("missing DIY slot id")?;
            definition["id"] = json!(id);
        }
        let mut summons = Map::new();
        if let Some(indices) = loadout["summons"].as_object() {
            for (id, index) in indices.iter().filter(|(_, index)| !index.is_null()) {
                summons.insert(id.clone(), self.definition(index)?);
            }
        }
        Ok((
            object([
                ("definition", definition),
                ("cultivate", cultivate.cloned().unwrap_or(Value::Null)),
                ("summons", Value::Object(summons)),
            ]),
            loadout["attached"].clone(),
        ))
    }

    pub fn resolve(&self, spec: &Value) -> Result<Value, String> {
        let input = spec_check::decode(spec)?;
        let PackedField {
            mut stage,
            roster: mut data,
            mut wave,
        } = self.resolve_input(&input)?;
        let fields = data.as_object_mut().unwrap();
        let wave = wave.as_object_mut().unwrap();
        let explicit = wave.shift_remove("explicitRoutes").unwrap();
        fields.append(wave);
        let stage = stage.as_object_mut().unwrap();
        fields.insert("routes".into(), stage.shift_remove("routes").unwrap());
        fields.insert("explicitRoutes".into(), explicit);
        fields.append(stage);
        Ok(data)
    }

    pub fn resolve_input(&self, input: &BattleInput) -> Result<PackedField, String> {
        if input.version() != self.version() {
            return Err(format!(
                "battle version {} differs from pack {}",
                input.version(),
                self.version()
            ));
        }
        Ok(PackedField {
            stage: self.stage_rows(input)?,
            roster: self.roster_rows(input)?,
            wave: self.wave_rows(input)?,
        })
    }

    fn stage_rows(&self, spec: &BattleInput) -> Result<Value, String> {
        let p = &self.0;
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
        let routes: Vec<_> = spec.routes().iter().map(route).collect();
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
            ("routes", Value::Array(routes)),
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

    fn roster_rows(&self, spec: &BattleInput) -> Result<Value, String> {
        let p = &self.0;
        let mut units = Vec::new();
        let mut tokens = Vec::new();
        let mut bench = Vec::new();
        for player in spec.players() {
            let inputs: Vec<_> = list(&player["units"])
                .iter()
                .chain(list(&player["commandReserves"]))
                .collect();
            let mut rows = Vec::new();
            let mut attachments = Vec::new();
            for u in &inputs {
                let (row, attached) = if u["kind"] == "token" {
                    let id = field(u, &["tokenId", "chessId"])
                        .as_str()
                        .ok_or("missing token id")?;
                    let owner = inputs.iter().find(|v| {
                        !u["ownerUid"].is_null()
                            && v["uid"] == u["ownerUid"]
                            && v["kind"] == "chess"
                    });
                    let token = if let Some(owner) = owner {
                        self.row(owner)?["summons"]
                            .get(id)
                            .ok_or_else(|| format!("unavailable token loadout {id}"))?
                    } else {
                        &p["tokenDefaults"][id]
                    };
                    (
                        object([
                            ("definition", self.definition(token)?),
                            ("summons", Value::Object(Map::new())),
                        ]),
                        Value::Null,
                    )
                } else {
                    self.chess_data(u)?
                };
                rows.push(row);
                attachments.push(attached);
            }
            units.push(rows);
            tokens.push(attachments);
            bench.push(
                list(&player["bench"])
                    .iter()
                    .map(|u| self.chess_data(u).map(|(row, _)| row))
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
        Ok(object([
            (
                "unit",
                object([("units", nested(units)), ("bench", nested(bench))]),
            ),
            ("token", nested(tokens)),
        ]))
    }

    fn wave_rows(&self, spec: &BattleInput) -> Result<Value, String> {
        let p = &self.0;
        let mut wave = Map::new();
        let mut pending: BTreeSet<_> = spec
            .spawns()
            .iter()
            .filter_map(|s| s["enemyKey"].as_str())
            .collect();
        let branches = spec
            .wave_id()
            .map_or(&Value::Null, |id| &p["bossBranches"][id]);
        for (_, phases) in branches.as_object().into_iter().flatten() {
            for phase in list(phases) {
                pending.extend(
                    list(phase)
                        .iter()
                        .filter_map(|spawn| spawn["enemyKey"].as_str()),
                );
            }
        }
        while let Some(id) = pending.pop_first() {
            if wave.contains_key(id) {
                continue;
            }
            if !p["wave"][id].is_object() {
                return Err(format!("missing enemy {id}"));
            }
            wave.insert(id.into(), p["wave"][id].clone());
            let overrides = &spec.enemy_overrides()[id]["talents"]["bbStr"];
            let ability = &p["wave"][id]["ability"];
            pending.extend(list(&ability["spawnKeys"]).iter().filter_map(Value::as_str));
            if let Some(child) = ability["childOverride"]
                .as_str()
                .and_then(|field| overrides[field].as_str())
                .or_else(|| ability["child"].as_str())
            {
                pending.insert(child);
            }
            for option in list(&ability["childOptions"]) {
                if let Some(child) = option["override"]
                    .as_str()
                    .and_then(|field| overrides[field].as_str())
                    .or_else(|| option["key"].as_str())
                {
                    pending.insert(child);
                }
            }
            for key in ["DeadSpawn.enemy_key", "deathrattle.enemy_key"] {
                if let Some(child) = overrides[key]
                    .as_str()
                    .or_else(|| p["children"][id][key].as_str())
                {
                    pending.insert(child);
                }
            }
        }
        let explicit: Vec<_> = spec.spawns().iter().map(|s| route(&s["route"])).collect();
        Ok(object([
            ("wave", Value::Object(wave)),
            ("bossBranches", branches.clone()),
            ("explicitRoutes", Value::Array(explicit)),
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use simcore_model::grid::Grid;

    #[test]
    fn rejects_mismatched_tables_and_invalid_loadouts() {
        let mut pack = Pack(json!({
            "version": "test", "effect":{"a":{}},
            "defs": [{
                "attackWindup": {"default": {"T": 1, "wait": 0, "mas": 1}},
                "skill": {"trigger": {"conditions": ["ALWAYS"]}}
            }], "units":{"x":{}},
            "wave":{}, "stages":{}, "tokenDefaults":{}, "bossBranches":{}
        }));
        let tables = json!({
            "config":{"version":{"id":"test"}}, "chess":{"x":{}}, "enemies":{},
            "stages":{}, "tokens":{}, "waves":{}
        });
        pack.check_tables(&tables).unwrap();
        pack.check_timings().unwrap();
        assert_eq!(pack.gaps().len(), OPTIONAL_TIMINGS.len());
        // A value of the wrong shape counts as missing, like the value itself.
        for (path, broken, what) in [
            ("/attackWindup", Value::Null, "wind-up"),
            ("/attackWindup/default", json!({}), "wind-up"),
            ("/skill/trigger/conditions", json!(false), "cast conditions"),
            ("/skill/trigger/conditions", json!([]), "cast conditions"),
        ] {
            let mut bad = pack.0.clone();
            *bad["defs"][0].pointer_mut(path).unwrap() = broken;
            assert!(
                Pack(bad).check_timings().unwrap_err().contains(what),
                "{path}"
            );
        }
        let gaps = |begin: Value, layers: Value, passive: Value, enemy: Value| {
            let mut data = pack.0.clone();
            data["defs"][0]["skill"]["beginAnim"] = begin;
            data["defs"][0]["skill"]["layers"] = layers;
            data["defs"][0]["passiveLayers"] = passive;
            data["wave"]["e"] = json!({"attackTiming": enemy});
            Pack(data).gaps().len()
        };
        let layer =
            json!([{"attribute":"ATK","layer":"ADDITION","key":"atk","component":"A","part":"1"}]);
        assert_eq!(
            gaps(
                json!(0.5),
                layer.clone(),
                layer,
                json!({"T":1,"wait":0,"mas":1})
            ),
            0
        );
        assert_eq!(
            gaps(json!({}), json!([{}]), json!(true), json!({})),
            OPTIONAL_TIMINGS.len()
        );
        pack.0["units"]["x"] = Value::Null;
        assert!(
            pack.check_tables(&tables)
                .unwrap_err()
                .contains("missing x")
        );
        pack.0["version"] = json!("wrong");
        assert!(pack.check_tables(&tables).unwrap_err().contains("version"));
        for n in [0, 7] {
            let unit = json!({"chessId":"x","potential":n});
            assert!(pack.chess_data(&unit).unwrap_err().contains("potential"));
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

        let pack = Pack(json!({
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
