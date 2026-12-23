//! Input validation: every field of a battle specification is either consumed by the core, known to
//! have no effect, or required to hold its neutral value. Anything else is rejected with the field's
//! name, and so are non-canonical encodings.
use serde_json::Value;
use simcore_model::battle_spec::{
    BOND, BOSS, CONTENT_INFO, CarryState, FLAGS, MAP_SOURCE, MARK, PLAYER, SPAWN, SPAWN_MODS, TOP,
    UNIT,
};

use simcore_model::{grid::FieldRect, json::num};

type Check = Result<(), String>;

fn keys(v: &Value, known: &[&str], what: &str) -> Check {
    let Some(o) = v.as_object() else {
        return Err(format!("spec {what} is not an object"));
    };
    match o.keys().find(|k| !known.contains(&k.as_str())) {
        Some(k) => Err(format!("spec field {what}.{k}")),
        None => Ok(()),
    }
}
fn list<'a>(v: &'a Value, what: &str) -> Result<&'a [Value], String> {
    match v {
        Value::Null => Ok(&[]),
        Value::Array(a) => Ok(a),
        _ => Err(format!("spec {what} is not a list")),
    }
}
fn empty(v: &Value, what: &str) -> Check {
    let blank = match v {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    };
    if blank {
        Ok(())
    } else {
        Err(format!("spec field {what} in use"))
    }
}
/// Absent, or a finite number satisfying `ok`.
fn number(v: &Value, what: &str, ok: impl Fn(f64) -> bool) -> Check {
    match v {
        Value::Null => Ok(()),
        Value::Number(n) if n.as_f64().is_some_and(|x| x.is_finite() && ok(x)) => Ok(()),
        _ => Err(format!("spec value {what}")),
    }
}
fn integer(v: &Value, what: &str, lo: i64, hi: i64) -> Check {
    match v.as_i64() {
        Some(n) if (lo..=hi).contains(&n) => Ok(()),
        _ => Err(format!("spec value {what}")),
    }
}
fn text_or_null(v: &Value, what: &str) -> Check {
    if v.is_null() || v.is_string() {
        Ok(())
    } else {
        Err(format!("spec value {what}"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BattleKind {
    Normal,
    Unite,
    Boss,
    Hidden,
}

impl BattleKind {
    pub fn is_final(self) -> bool {
        matches!(self, Self::Boss | Self::Hidden)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Unite => "unite",
            Self::Boss => "boss",
            Self::Hidden => "hidden",
        }
    }
}

/// Validated inputs of one field. Content records are borrowed in their original order.
#[derive(Debug)]
pub struct BattleInput<'a>(FieldValues<'a>);

impl<'a> std::ops::Deref for BattleInput<'a> {
    type Target = FieldValues<'a>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Debug)]
pub struct FieldValues<'a> {
    pub kind: BattleKind,
    pub seed: u32,
    pub rect: FieldRect,
    pub mode: &'a Value,
    pub stage_id: &'a str,
    pub version: &'a Value,
    pub wave_id: Option<&'a str>,
    pub players: &'a [Value],
    pub spawns: &'a [Value],
    pub routes: &'a [Value],
    pub enemy_overrides: &'a Value,
    pub enemy_scale: &'a Value,
    pub layer_gains: bool,
    pub dp_init: f64,
    pub dp_rate: f64,
    pub dp_max: f64,
    pub start_cool: f64,
    /// Fight seconds our pieces stand on the field before the wave's schedule starts (`flags.leadIn`).
    pub lead_in: f64,
    pub time_limit: f64,
    pub pool: Option<(f64, f64)>,
}

/// Borrowed season rows for this field.
#[derive(Clone, Copy)]
pub struct FieldData<'a> {
    pub stage: &'a Value,
    pub roster: &'a Value,
    pub wave: &'a Value,
}

impl<'a> FieldData<'a> {
    /// One value that holds all three kinds of rows.
    pub fn shared(data: &'a Value) -> Self {
        Self {
            stage: data,
            roster: data,
            wave: data,
        }
    }
}

impl BattleInput<'_> {
    pub fn rect(&self) -> FieldRect {
        self.rect
    }
    pub fn stage_id(&self) -> &str {
        self.stage_id
    }
    pub fn version(&self) -> &Value {
        self.version
    }
    pub fn wave_id(&self) -> Option<&str> {
        self.wave_id
    }
    pub fn players(&self) -> &[Value] {
        self.players
    }
    pub fn spawns(&self) -> &[Value] {
        self.spawns
    }
    pub fn routes(&self) -> &[Value] {
        self.routes
    }
    pub fn enemy_overrides(&self) -> &Value {
        self.enemy_overrides
    }
}

pub fn check(spec: &Value) -> Check {
    decode(spec).map(|_| ())
}

pub fn decode(spec: &Value) -> Result<BattleInput<'_>, String> {
    let seed = spec["seed"].as_u64().and_then(|n| u32::try_from(n).ok());
    decode_fields(
        spec,
        seed,
        list(&spec["players"], "players"),
        list(&spec["spawns"], "spawns"),
    )
}

/// A native field owns its header, seats and spawn schedule independently.
pub fn decode_native<'a>(
    header: &'a Value,
    seed: u32,
    players: &'a [Value],
    spawns: &'a [Value],
) -> Result<BattleInput<'a>, String> {
    decode_fields(header, Some(seed), Ok(players), Ok(spawns))
}

fn decode_fields<'a>(
    spec: &'a Value,
    seed: Option<u32>,
    players: Result<&'a [Value], String>,
    spawns: Result<&'a [Value], String>,
) -> Result<BattleInput<'a>, String> {
    keys(spec, TOP, "spec")?;
    let kind = match spec["kind"].as_str() {
        Some("normal") => BattleKind::Normal,
        Some("unite") => BattleKind::Unite,
        Some("boss") => BattleKind::Boss,
        Some("hidden") => BattleKind::Hidden,
        _ => return Err(format!("battle kind {}", spec["kind"])),
    };
    let boss = kind.is_final();
    let unite = kind == BattleKind::Unite;
    if !(spec["content"].is_null() || spec["content"] == "full") {
        return Err(format!("content mode {}", spec["content"]));
    }
    if boss && !spec["boss"].is_null() {
        let pool = &spec["boss"];
        keys(pool, BOSS, "boss")?;
        number(&pool["poolMax"], "boss.poolMax", |x| x >= 1.)?;
        number(&pool["poolHp"], "boss.poolHp", |x| x >= 0.)?;
    } else {
        empty(&spec["boss"], "boss")?;
    }
    // Only a nonzero seed is accepted.
    let seed = seed.filter(|&n| n != 0).ok_or("spec value seed")?;
    text_or_null(&spec["modeId"], "modeId")?;
    let stage_id = spec["stageId"].as_str().ok_or("spec value stageId")?;
    let rect = &spec["rect"];
    keys(rect, &["r0", "r1", "c0", "c1"], "rect")?;
    let rect = FieldRect::parse(rect).map_err(|_| "spec value rect")?;
    // Null means the default limit; a non-positive number would be coerced to it.
    number(&spec["timeLimit"], "timeLimit", |x| x > 0.)?;
    let flags = &spec["flags"];
    if !flags.is_null() {
        keys(flags, FLAGS, "flags")?;
        if !(flags["layerGainsEnabled"].is_null() || flags["layerGainsEnabled"].is_boolean()) {
            return Err("spec value flags.layerGainsEnabled".into());
        }
        let scale = &flags["enemyScale"];
        if boss && !scale.is_null() {
            keys(scale, SPAWN_MODS, "flags.enemyScale")?;
            for key in ["hpMul", "atkMul", "speedMul", "aspdAdd", "supplyHpMul"] {
                number(&scale[key], &format!("flags.enemyScale.{key}"), |_| true)?;
            }
        } else {
            empty(scale, "flags.enemyScale")?;
        }
        for k in ["dpInit", "dpPerSec", "dpMax", "startOpCooldown", "leadIn"] {
            number(&flags[k], &format!("flags.{k}"), |x| x >= 0.)?;
        }
    }
    if let Some(overrides) = spec["enemyOverrides"].as_object() {
        for (key, o) in overrides {
            keys(
                o,
                &["stats", "talents", "skills"],
                &format!("enemyOverrides.{key}"),
            )?;
            if !o["stats"].is_null() {
                keys(
                    &o["stats"],
                    &[
                        "maxHp",
                        "hp",
                        "atk",
                        "def",
                        "res",
                        "moveSpeed",
                        "bat",
                        "aspd",
                        "rangeRadius",
                        "rawRangeRadius",
                        "massLevel",
                        "lpr",
                        "blockCnt",
                    ],
                    "enemyOverrides.stats",
                )?;
                for (k, v) in o["stats"].as_object().into_iter().flatten() {
                    number(v, &format!("enemyOverrides.stats.{k}"), |_| true)?;
                }
                // V3 achunt wave overrides preserve both forms of the same radius.
                let stats = &o["stats"];
                if let Some(raw) = stats.get("rawRangeRadius")
                    && (raw.as_f64().is_none() || raw.as_f64() != stats["rangeRadius"].as_f64())
                {
                    return Err("spec value enemyOverrides.stats.rawRangeRadius".into());
                }
            }
        }
    } else if !spec["enemyOverrides"].is_null() {
        return Err("spec value enemyOverrides".into());
    }
    let players = players?;
    let paired_final = boss && !spec["boss"].is_null();
    if players.len() != 1 && !((unite || paired_final) && players.len() == 2) {
        return Err(
            "requires a single-owner field, two helpers or a paired final field with a pool".into(),
        );
    }
    // A leader field gains layers (each player its own); a 联防 field does not.
    if players.len() > 1 && !paired_final && spec["flags"]["layerGainsEnabled"] == true {
        return Err("shared-field layerGainsEnabled".into());
    }
    let mut owners = Vec::with_capacity(players.len());
    for player in players {
        keys(player, PLAYER, "player")?;
        let Some(owner) = player["playerId"].as_str() else {
            return Err("spec value playerId".into());
        };
        if owners.contains(&owner) {
            return Err(format!("duplicate playerId {owner}"));
        }
        owners.push(owner);
        if !boss && player["side"] == "R" {
            return Err("spec value side".into());
        }
        number(&player["colOffset"], "colOffset", |x| x.fract() == 0.)?;
        number(&player["rowOffset"], "rowOffset", |x| x.fract() == 0.)?;
        if !(player["coords"].is_null()
            || player["coords"] == "board"
            || player["coords"] == "field")
        {
            return Err("spec value coords".into());
        }
        if !player["bondEffectOverrides"].is_null()
            && !player["bondEffectOverrides"]
                .as_object()
                .is_some_and(|map| map.values().all(Value::is_string))
        {
            return Err("spec value bondEffectOverrides".into());
        }
        if !player["deviceOverrides"].is_null() && !player["deviceOverrides"].is_object() {
            return Err("spec value deviceOverrides".into());
        }
        text_or_null(&player["bandId"], "bandId")?;
        text_or_null(&player["commandEffectId"], "commandEffectId")?;
        for (id, bond) in player["bonds"].as_object().into_iter().flatten() {
            keys(bond, BOND, &format!("bonds.{id}"))?;
        }
        let info = &player["contentInfo"];
        if !info.is_null() {
            keys(info, CONTENT_INFO, "contentInfo")?;
            if !list(&info["matchBands"], "contentInfo.matchBands")?
                .iter()
                .all(Value::is_string)
            {
                return Err("spec value contentInfo.matchBands".into());
            }
            for field in ["mapCommands", "globalMapEffects"] {
                let label = format!("contentInfo.{field}");
                let mut seats = std::collections::BTreeSet::new();
                for source in list(&info[field], &label)? {
                    keys(source, MAP_SOURCE, &label)?;
                    let seat = source["seat"]
                        .as_u64()
                        .filter(|&n| n < 4)
                        .ok_or_else(|| format!("spec value {label}.seat"))?;
                    if field == "mapCommands" && !seats.insert(seat) {
                        return Err(format!("duplicate {label} seat {seat}"));
                    }
                    text_or_null(&source["bandId"], &format!("{label}.bandId"))?;
                    if source["effectId"].as_str().is_none_or(str::is_empty)
                        || source["goldenChess"].as_u64().is_none()
                    {
                        return Err(format!("spec value {label} effectId or goldenChess"));
                    }
                }
            }
        }
        for e in list(&player["playerEffects"], "playerEffects")? {
            if !e.is_object() {
                return Err("spec value playerEffects[]".into());
            }
        }
        for mark in list(&player["commandMarks"], "commandMarks")? {
            keys(mark, MARK, "commandMarks")?;
            if !mark["row"].is_null() || !mark["col"].is_null() {
                integer(&mark["row"], "commandMarks[].row", 0, 18)?;
                integer(&mark["col"], "commandMarks[].col", 0, 20)?;
            }
            for key in ["tag", "itemId", "enemyId", "healPlayerId"] {
                text_or_null(&mark[key], &format!("commandMarks[].{key}"))?;
            }
            for key in ["prepApplied", "persistent"] {
                if !mark[key].is_null() && !mark[key].is_boolean() {
                    return Err(format!("spec value commandMarks[].{key}"));
                }
            }
            number(&mark["coin"], "commandMarks[].coin", |_| true)?;
            number(&mark["heal"], "commandMarks[].heal", |v| v >= 0.)?;
        }
        let units = list(&player["units"], "units")?;
        let reserves = list(&player["commandReserves"], "commandReserves")?;
        let bench = list(&player["bench"], "bench")?;
        let bench_keys = [UNIT, &["idx", "bonds"]].concat();
        for (unit, reserve, benched) in units
            .iter()
            .map(|unit| (unit, false, false))
            .chain(reserves.iter().map(|unit| (unit, true, false)))
            .chain(bench.iter().map(|unit| (unit, false, true)))
        {
            if benched {
                keys(unit, &bench_keys, "bench[]")?;
                integer(&unit["idx"], "bench[].idx", 0, i32::MAX as i64)?;
                if unit["kind"] != "chess"
                    || !list(&unit["bonds"], "bench[].bonds")?
                        .iter()
                        .all(Value::is_string)
                {
                    return Err("spec value bench[]".into());
                }
            } else {
                keys(unit, UNIT, "unit")?;
                integer(&unit["row"], "unit.row", 0, 18)?;
                integer(&unit["col"], "unit.col", 0, 20)?;
            }
            if !(unit["dir"].is_null()
                || matches!(unit["dir"].as_str(), Some("UP" | "RIGHT" | "DOWN" | "LEFT")))
            {
                return Err("spec value unit.dir".into());
            }
            if !(unit["abs"].is_null() || unit["abs"].is_boolean()) {
                return Err("spec value unit.abs".into());
            }
            CarryState::parse(&unit["carryState"])?;
            if reserve {
                let target = &unit["commandReserveFor"];
                if unit["kind"] != "chess"
                    || target.as_i64().is_none()
                    || !units
                        .iter()
                        .any(|u| u["kind"] == "chess" && u["uid"] == *target)
                {
                    return Err("spec value commandReserves[].commandReserveFor".into());
                }
            } else {
                empty(&unit["commandReserveFor"], "unit.commandReserveFor")?;
            }
            if !(unit["standIn"].is_null() || unit["standIn"].is_boolean()) {
                return Err("spec value unit.standIn".into());
            }
            if !unit["diy"].is_null() {
                let pick = &unit["diy"];
                keys(pick, &["charId", "skillIndex", "uniEquipId"], "unit.diy")?;
                let valid_id = |s: &str| {
                    !s.is_empty()
                        && s.len() <= 64
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                };
                if !pick["charId"].as_str().is_some_and(valid_id) {
                    return Err("spec value unit.diy.charId".into());
                }
                if !pick["skillIndex"].is_null() {
                    integer(&pick["skillIndex"], "unit.diy.skillIndex", 0, 9)?;
                }
                if !pick["uniEquipId"].is_null()
                    && !pick["uniEquipId"].as_str().is_some_and(valid_id)
                {
                    return Err("spec value unit.diy.uniEquipId".into());
                }
            }
            if !unit["potential"].is_null() {
                integer(&unit["potential"], "unit.potential", 1, 6)?;
            }
            if unit["kind"] == "token" && (unit["diy"].is_object() || unit["standIn"] == true) {
                return Err("spec token with alternate operator loadout".into());
            }
            if !matches!(unit["kind"].as_str(), Some("chess" | "token")) {
                return Err("spec value unit.kind".into());
            }
            for item in list(&unit["items"], "unit.items")? {
                if !item.is_string() {
                    return Err("spec value unit.items".into());
                }
            }
        }
    }
    let member_or_absent =
        |value: &Value| value.is_null() || value.as_str().is_some_and(|id| owners.contains(&id));
    let spawns = spawns?;
    for spawn in spawns {
        keys(spawn, SPAWN, "spawn")?;
        if !spawn["enemyKey"].is_string() {
            return Err("spec value spawn.enemyKey".into());
        }
        number(&spawn["time"], "spawn.time", |x| x >= 0.)?;
        number(&spawn["interval"], "spawn.interval", |x| x >= 0.)?;
        number(&spawn["count"], "spawn.count", |x| {
            x >= 1. && x.fract() == 0.
        })?;
        number(&spawn["routeIndex"], "spawn.routeIndex", |x| {
            x >= 0. && x.fract() == 0.
        })?;
        if !spawn["mods"].is_null() {
            keys(&spawn["mods"], SPAWN_MODS, "spawn.mods")?;
            for k in [
                "hpMul",
                "atkMul",
                "defMul",
                "resMul",
                "speedMul",
                "aspdAdd",
                "supplyHpMul",
            ] {
                number(&spawn["mods"][k], &format!("spawn.mods.{k}"), |_| true)?;
            }
        }
        if !(spawn["tag"].is_null()
            || (boss && spawn["tag"] == "boss")
            || matches!(spawn["tag"].as_str(), Some("bounty" | "duck" | "part")))
        {
            return Err(format!("spawn tag {}", spawn["tag"]));
        }
        if !member_or_absent(&spawn["ownerPlayerId"]) {
            return Err("spec value spawn.ownerPlayerId".into());
        }
        text_or_null(&spawn["sourcePlayerId"], "spawn.sourcePlayerId")?;
        if !spawn["bounty"].is_null() {
            keys(
                &spawn["bounty"],
                &["coins", "ownerPlayerId"],
                "spawn.bounty",
            )?;
            number(&spawn["bounty"]["coins"], "spawn.bounty.coins", |x| x >= 0.)?;
            if unite {
                text_or_null(
                    &spawn["bounty"]["ownerPlayerId"],
                    "spawn.bounty.ownerPlayerId",
                )?;
            } else if !member_or_absent(&spawn["bounty"]["ownerPlayerId"]) {
                return Err("spec value spawn.bounty.ownerPlayerId".into());
            }
        }
        if !spawn["pos"].is_null() {
            let ok = spawn["pos"]
                .as_array()
                .is_some_and(|p| p.len() == 2 && p.iter().all(|v| v.as_i64().is_some()));
            if !ok {
                return Err("spec value spawn.pos".into());
            }
        }
        if !(spawn["countInTotal"].is_null() || spawn["countInTotal"].is_boolean()) {
            return Err("spec value spawn.countInTotal".into());
        }
    }
    Ok(BattleInput(FieldValues {
        kind,
        seed,
        rect,
        stage_id,
        version: &spec["version"],
        mode: &spec["modeId"],
        wave_id: spec["waveId"].as_str(),
        players,
        spawns,
        routes: simcore_model::json::list(&spec["routes"]),
        enemy_overrides: &spec["enemyOverrides"],
        enemy_scale: &flags["enemyScale"],
        layer_gains: flags["layerGainsEnabled"]
            .as_bool()
            .unwrap_or(kind == BattleKind::Normal),
        dp_init: num(flags, "dpInit", 10.),
        dp_rate: num(flags, "dpPerSec", 1.),
        dp_max: num(flags, "dpMax", 99.),
        start_cool: num(flags, "startOpCooldown", 3.),
        lead_in: num(flags, "leadIn", 0.),
        time_limit: num(spec, "timeLimit", if boss { f64::INFINITY } else { 60. }),
        pool: spec["boss"].as_object().filter(|_| boss).map(|_| {
            let max = num(&spec["boss"], "poolMax", 1.).max(1.);
            (num(&spec["boss"], "poolHp", 0.).clamp(0., max), max)
        }),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_seat_uses_the_wire_checks_and_error_order() {
        let spec = json!({"kind":"normal","seed":1,"stageId":"test","rect":{"r0":9,"r1":12,"c0":0,"c1":10},
            "players":[{"playerId":"p"}],"spawns":[{"enemyKey":"e","ownerPlayerId":"p"}]});
        for (key, value) in [
            ("kind", json!("normal")),
            ("kind", json!("unknown")),
            ("seed", json!(0)),
            ("players", json!([{"playerId":"p","side":"R"}])),
            (
                "players",
                json!([{"playerId":"p","units":[{"kind":"wrong"}]}]),
            ),
            ("spawns", json!([{"enemyKey":"e","ownerPlayerId":"other"}])),
            ("spawns", json!([{"enemyKey":null}])),
            ("enemyOverrides", json!(true)),
            ("rect", json!({"r0":-1})),
            ("unexpected", json!(false)),
        ] {
            let mut wire = spec.clone();
            wire[key] = value;
            let mut header = wire.clone();
            let player = header["players"].take();
            let spawns = header["spawns"].take();
            let seed = header["seed"].take().as_u64().unwrap() as u32;
            let native = decode_native(
                &header,
                seed,
                player.as_array().unwrap(),
                spawns.as_array().unwrap(),
            );
            assert_eq!(
                format!("{native:?}"),
                format!("{:?}", decode(&wire)),
                "{key}"
            );
        }
    }

    #[test]
    fn decoded_field_keeps_limits_resources_and_the_final_pool() {
        let mut spec = json!({"kind":"normal","seed":4294967295u32,"stageId":"test",
            "rect":{"r0":9,"r1":12,"c0":0,"c1":10},"players":[{"playerId":"p"}]});
        let normal = decode(&spec).unwrap();
        assert_eq!(normal.seed, u32::MAX);
        assert!(normal.rect.contains(9, 0) && normal.rect.contains(12, 10));
        assert!(!normal.rect.contains(8, 0) && !normal.rect.contains(12, 11));
        assert_eq!(normal.time_limit, 60.);
        assert!(normal.layer_gains && normal.pool.is_none());
        // A spec without the opening starts its schedule with the fight.
        assert_eq!((normal.lead_in, normal.start_cool), (0., 3.));
        spec["flags"] = json!({"leadIn":3.9,"startOpCooldown":4.1});
        let opened = decode(&spec).unwrap();
        assert_eq!((opened.lead_in, opened.start_cool), (3.9, 4.1));
        spec["flags"] = json!({"leadIn":-1});
        assert_eq!(decode(&spec).unwrap_err(), "spec value flags.leadIn");
        spec["kind"] = json!("hidden");
        spec["flags"] = json!({"dpInit":0,"startOpCooldown":0});
        spec["boss"] = json!({"poolMax":8,"poolHp":11});
        let hidden = decode(&spec).unwrap();
        assert!(hidden.time_limit.is_infinite() && !hidden.layer_gains);
        assert_eq!((hidden.dp_init, hidden.start_cool), (0., 0.));
        assert_eq!(hidden.pool, Some((8., 8.)));
        spec["rect"]["c1"] = json!(i64::MAX);
        assert_eq!(decode(&spec).unwrap_err(), "spec value rect");
    }

    #[test]
    fn mirrored_enemy_range_override_keeps_the_runtime_radius_authoritative() {
        let mut spec = json!({"kind":"normal","seed":1,"stageId":"test",
            "rect":{"r0":9,"r1":12,"c0":0,"c1":10},"players":[{"playerId":"p"}],
            "enemyOverrides":{"enemy_9017_achunt":{"stats":{"rangeRadius":0.8,"rawRangeRadius":0.8}}}});
        assert_eq!(check(&spec), Ok(()));
        for radius in [json!(0.9), Value::Null] {
            spec["enemyOverrides"]["enemy_9017_achunt"]["stats"]["rangeRadius"] = radius;
            assert_eq!(
                check(&spec),
                Err("spec value enemyOverrides.stats.rawRangeRadius".into())
            );
        }
    }

    // Players on the same leader field each gain
    // their own layers. A support field grants none.
    #[test]
    fn leader_layer_class_shared_leader_field_may_gain_layers_unite_may_not() {
        let mut spec = json!({"kind":"boss","seed":1,"stageId":"test",
            "rect":{"r0":0,"r1":5,"c0":0,"c1":20},"boss":{"poolMax":8,"poolHp":8},
            "flags":{"layerGainsEnabled":true},
            "players":[{"playerId":"a","side":"R"},{"playerId":"b","side":"L"}]});
        assert_eq!(check(&spec), Ok(()));
        assert!(decode(&spec).unwrap().layer_gains);
        spec["kind"] = json!("unite");
        spec["rect"] = json!({"r0":9,"r1":12,"c0":0,"c1":20});
        spec["boss"] = Value::Null;
        spec["players"][0]["side"] = json!("L");
        assert_eq!(check(&spec), Err("shared-field layerGainsEnabled".into()));
    }

    #[test]
    fn persistent_tile_mark_requires_both_coordinates() {
        let mut spec = json!({"kind":"normal","seed":1,"stageId":"example",
        "rect":{"r0":9,"r1":12,"c0":2,"c1":10},
        "players":[{"playerId":"p","commandMarks":[
            {"id":7,"row":9,"col":3,"persistent":true,"coin":1,"enemyId":"enemy_9038_achest"},
            {"id":8,"healPlayerId":"p2","heal":2,"prepApplied":true}
        ]}]});
        assert_eq!(check(&spec), Ok(()));
        spec["players"][0]["commandMarks"][0]["col"] = Value::Null;
        assert!(check(&spec).unwrap_err().contains("commandMarks[].col"));
    }

    #[test]
    fn command_reserves_require_a_deployed_chess_target() {
        let unit = json!({"kind":"chess","uid":7,"row":1,"col":1});
        let mut reserve = unit.clone();
        reserve["uid"] = json!(8);
        reserve["commandReserveFor"] = json!(7);
        let spec = json!({"kind":"normal","seed":1,"stageId":"example",
            "rect":{"r0":0,"r1":2,"c0":0,"c1":2},
            "players":[{"playerId":"p","units":[unit],"commandReserves":[reserve]}]});
        assert_eq!(check(&spec), Ok(()));
        for (path, value, error) in [
            (
                "/players/0/commandReserves",
                json!({}),
                "commandReserves is not a list",
            ),
            (
                "/players/0/commandReserves/0/kind",
                json!("token"),
                "commandReserves[].commandReserveFor",
            ),
            (
                "/players/0/commandReserves/0/commandReserveFor",
                json!("7"),
                "commandReserves[].commandReserveFor",
            ),
            (
                "/players/0/commandReserves/0/commandReserveFor",
                json!(42),
                "commandReserves[].commandReserveFor",
            ),
            (
                "/players/0/units/0/kind",
                json!("token"),
                "commandReserves[].commandReserveFor",
            ),
            ("/players/0/commandReserves/0/row", json!(-1), "unit.row"),
        ] {
            let mut bad = spec.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(check(&bad).unwrap_err().contains(error), "{path}");
        }
        let mut bad = spec;
        bad["players"][0]["units"][0]["commandReserveFor"] = json!(7);
        assert!(check(&bad).unwrap_err().contains("unit.commandReserveFor"));
    }
}
