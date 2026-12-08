//! A versioned, externally generated season pack. Resolve battle-owned input without a JS runtime.
use crate::spec_check::{self, BattleInput};
use serde_json::{Map, Value, json};
use simcore_model::json::{list, number as finite_number};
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
        out.push(json!({"type":kind,"pos":pos,"time":time}));
    }
    object([
        ("motion", json!(if fly { "FLY" } else { "WALK" })),
        ("start", pair(field(v, &["start", "s", "startPosition"]))),
        ("end", pair(field(v, &["end", "e", "endPosition"]))),
        ("checkpoints", Value::Array(out)),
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
        Ok(Self(p))
    }
    pub fn version(&self) -> &str {
        self.0["version"].as_str().expect("validated pack version")
    }
    pub fn effects(&self) -> &Value {
        &self.0["effect"]
    }
    /// Overlay optional per-enemy entrance delays (`season/bornDelay.json`: `{enemy_key: seconds}`)
    /// onto wave records that do not already carry an explicit `bornDelay`.
    pub fn apply_born_delays(&mut self, table: &Value) -> Result<(), String> {
        let entries = table
            .as_object()
            .ok_or("optional bornDelay table must be a JSON object")?;
        let mut parsed = Vec::with_capacity(entries.len());
        for (key, delay) in entries {
            let Some(seconds) = delay.as_f64().filter(|v| v.is_finite() && *v >= 0.) else {
                return Err(format!("invalid bornDelay value for {key}"));
            };
            parsed.push((key.as_str(), seconds));
        }
        let Some(wave) = self.0.get_mut("wave").and_then(Value::as_object_mut) else {
            return Ok(());
        };
        for (key, seconds) in parsed {
            if let Some(record) = wave.get_mut(key).and_then(Value::as_object_mut)
                && record.get("bornDelay").is_none_or(Value::is_null)
            {
                record.insert("bornDelay".into(), Value::from(seconds));
            }
        }
        Ok(())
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
                Some(Value::Null) => {} // JS falls back to the normal body when this chess has no stand-in.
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
            let template = &self.0["units"][id];
            definition["id"] = json!(id);
            definition["baseId"] = template["diyBase"].clone();
            definition["diyFor"] = template["diyBase"].clone();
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
        Ok(PackedField {
            stage: self.stage_rows(input)?,
            roster: self.roster_rows(input)?,
            wave: self.wave_rows(input),
        })
    }

    pub fn stage_rows(&self, spec: &BattleInput) -> Result<Value, String> {
        let p = &self.0;
        if spec.version() != &p["version"] {
            return Err("season pack version mismatch".into());
        }
        let stage = &p["stages"][spec.stage_id()];
        if list(&stage["cells"]).len() != 399 || list(&stage["keys"]).len() != 399 {
            return Err("invalid packed stage".into());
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
        Ok(object([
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

    pub fn roster_rows(&self, spec: &BattleInput) -> Result<Value, String> {
        let p = &self.0;
        let mut units = Vec::new();
        let mut tokens = Vec::new();
        let mut bench = Vec::new();
        let mut hand = Vec::new();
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
            let switching: Vec<_> = player["bonds"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(bond, state)| {
                    if state["active"] != true {
                        return false;
                    }
                    let original = p["effect"]["synergies"][*bond]["effect_id"].as_str();
                    let replacement =
                        original.and_then(|id| player["bondEffectOverrides"][id].as_str());
                    if replacement.or(original) == Some("bondeffect_kazimierz_2") {
                        return finite_number(&state["tier"]).is_some_and(|tier| tier >= 2.)
                            || finite_number(&state["count"]).is_some_and(|count| count >= 6.);
                    }
                    replacement.is_some_and(|id| {
                        list(&p["effect"]["effects"][id]).iter().any(|buff| {
                            finite_number(&buff["p"]["switch_cnt_max"]).is_some_and(|cap| cap > 0.)
                        })
                    })
                })
                .map(|(bond, _)| bond)
                .collect();
            let mut replacements = Map::new();
            for piece in list(&player["contentInfo"]["handPieces"]) {
                if let Some(slot) = piece["slot"].as_u64()
                    && switching.iter().any(|id| {
                        list(&piece["bonds"]).iter().any(|bond| bond == *id)
                            && (*id != "kazimierzShip"
                                || piece["position"]
                                    .as_str()
                                    .is_some_and(|position| position.eq_ignore_ascii_case("MELEE")))
                    })
                {
                    let unit = json!({"chessId":piece["id"]});
                    let row = self.chess_data(&unit).map_or(Value::Null, |(row, _)| row);
                    replacements.insert(slot.to_string(), row);
                }
            }
            hand.push(replacements);
        }
        let hand = Value::Array(hand.into_iter().map(Value::Object).collect());
        Ok(object([
            (
                "unit",
                object([
                    ("units", nested(units)),
                    ("bench", nested(bench)),
                    ("hand", hand),
                ]),
            ),
            ("token", nested(tokens)),
        ]))
    }

    pub fn wave_rows(&self, spec: &BattleInput) -> Value {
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
        object([
            ("wave", Value::Object(wave)),
            ("bossBranches", branches.clone()),
            ("explicitRoutes", Value::Array(explicit)),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use simcore_model::grid::Grid;

    #[test]
    fn non_combat_bench_and_bag_tiles_cannot_be_deployed_or_summoned_on() {
        let mut raw_cells = vec![json!(128); 399];
        let mut keys = vec![json!("tile_forbidden"); 399];
        raw_cells[5] = json!(208);
        keys[5] = json!("tile_achand");
        raw_cells[21 + 5] = json!(208);
        keys[21 + 5] = json!("tile_acbag");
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
        for p in [(0, 5), (1, 5)] {
            assert!(!grid.combat_tile(p));
            assert!(!grid.buildable(p));
            assert!(!grid.can_stand_ranged(p));
            assert!(!grid.can_stand(p));
            assert!(grid.fly_passable(p));
        }
        assert!(grid.buildable((3, 5)));
        assert!(grid.can_stand_ranged((3, 5)));
    }

    #[test]
    fn born_delay_overlay_fills_missing_entries_and_preserves_explicit_values() {
        let mut pack = Pack(json!({
            "version": "act3autochess@V3_1_1",
            "wave": {
                "enemy_a": {"key": "enemy_a"},
                "enemy_b": {"key": "enemy_b", "bornDelay": null},
                "enemy_c": {"key": "enemy_c", "bornDelay": 1.25},
                "enemy_d": {"key": "enemy_d"}
            }
        }));
        pack.apply_born_delays(&json!({
            "enemy_a": 2.5,
            "enemy_b": 1.0,
            "enemy_c": 9.0,
            "enemy_unknown": 3.0
        }))
        .expect("apply valid bornDelay overlay");
        assert_eq!(pack.0["wave"]["enemy_a"]["bornDelay"], json!(2.5));
        assert_eq!(pack.0["wave"]["enemy_b"]["bornDelay"], json!(1.0));
        assert_eq!(pack.0["wave"]["enemy_c"]["bornDelay"], json!(1.25));
        assert!(pack.0["wave"].get("enemy_unknown").is_none());

        assert!(
            pack.apply_born_delays(&json!({"enemy_d": 4.0, "enemy_e": -1.0}))
                .is_err()
        );
        assert!(pack.0["wave"]["enemy_d"].get("bornDelay").is_none());
        assert!(pack.apply_born_delays(&json!([])).is_err());

        let mut no_wave = Pack(json!({"version": "act3autochess@V3_1_1", "wave": []}));
        assert!(
            no_wave
                .apply_born_delays(&json!({"enemy_a": -1.0}))
                .is_err()
        );
    }
}
