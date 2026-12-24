use crate::{
    array, entries, gamedata::GameData, int, num, number, pick, positive_int, shuffle, truthy,
};
use serde_json::{Map, Value, json};
use simcore_model::rng::{Rng, derive};

mod preview;

const ACLOON: &str = "enemy_9012_acloon";
const DEFAULT_PLACEHOLDERS: [(&str, &str, bool); 6] = [
    ("N", "normal", false),
    ("E", "elite", false),
    ("S", "special", false),
    ("NF", "normal", true),
    ("EF", "elite", true),
    ("SF", "special", true),
];
const MIN_ACTION_INTERVAL_RATIO: f64 = 0.05;
const MAX_ACTION_UNITS: i32 = 50; // most units in one spawn action
const UNITE_OWNER_STEP: f64 = 0.5;
const UNITE_MAX_UNIT_STEP: f64 = 5.;
const BOSS_MID_COL: f64 = 10.;

pub fn weighted_pick<'a, T>(rng: &mut Rng, pairs: &'a [(T, f64)]) -> Option<&'a T> {
    let total: f64 = pairs.iter().map(|(_, w)| w.max(0.)).sum();
    if total <= 0. {
        return pairs.first().map(|p| &p.0);
    }
    let mut r = rng.draw() * total;
    for (id, w) in pairs {
        r -= w.max(0.);
        if r < 0. {
            return Some(id);
        }
    }
    pairs.last().map(|p| &p.0)
}

pub fn round_half_even(x: f64) -> f64 {
    let lower = x.floor();
    if x - lower == 0.5 {
        if lower % 2. == 0. { lower } else { lower + 1. }
    } else {
        (x + 0.5).floor()
    }
}

fn generation(gd: &GameData) -> &Value {
    &gd.factions()["generation"]
}
fn type_count(gd: &GameData, ty: &str) -> i32 {
    let row = &gd.factions()["types"][ty];
    if gd.is_solo()
        && let Some(n) = int(&row["countSingle"]).filter(|n| *n > 0)
    {
        return n;
    }
    positive_int(&row["count"], 3)
}
fn special_type_count(gd: &GameData) -> i32 {
    let g = generation(gd);
    if gd.is_solo()
        && let Some(n) = int(&g["specialEnemyNumSingle"]).filter(|n| *n > 0)
    {
        return n;
    }
    int(&g["specialEnemyNum"]).unwrap_or(3)
}

pub fn is_fly_key(gd: &GameData, key: &str) -> bool {
    gd.enemy(key).is_some_and(|e| {
        e["isFlyEnemy"]
            .as_bool()
            .unwrap_or(e["stats"]["motion"] == "FLY")
    })
}

pub fn attr_power(gd: &GameData, key: &str) -> f64 {
    let Some(e) = gd.enemy(key) else { return 0. };
    if let Some(power) = e["attrPower"].as_f64() {
        return power;
    }
    let s = &e["stats"];
    let bf = &generation(gd)["beFactors"];
    let term = |stat: &str, factor: &str, default| {
        let f = if bf[factor].is_null() {
            default
        } else {
            number(&bf[factor])
        };
        (num(&s[stat], 0.) * f) as f32
    };
    f64::from(
        ((term("atk", "atk", 5.) + term("maxHp", "hp", 1.)) + term("def", "def", 3.))
            + term("res", "res", 3.),
    )
}

fn be_factor(gd: &GameData, key: &str) -> f64 {
    gd.enemy(key)
        .and_then(|e| e["beFactor"].as_f64())
        .filter(|n| *n > 0.)
        .unwrap_or(1.)
}

pub fn replaced_count(gd: &GameData, template_key: &str, n: i32, new_key: &str) -> i32 {
    let g = generation(gd);
    let min = int(&g["minReplacedEnemyCount"])
        .unwrap_or(1)
        .clamp(1, MAX_ACTION_UNITS);
    let max = int(&g["maxReplacedEnemyCount"])
        .unwrap_or(5)
        .clamp(1, MAX_ACTION_UNITS);
    let origin = (f64::from((f64::from(n) * attr_power(gd, template_key)) as f32)
        / be_factor(gd, template_key)) as f32;
    let unit = (attr_power(gd, new_key) / be_factor(gd, new_key)) as f32;
    if unit <= 0. || unit.is_nan() {
        return min;
    }
    (round_half_even(f64::from(origin / unit)) as i32)
        .min(max)
        .max(min)
}

fn placeholder_map(gd: &GameData) -> std::borrow::Cow<'_, Value> {
    let ph = &generation(gd)["placeholders"];
    if ph.is_object() {
        return std::borrow::Cow::Borrowed(ph);
    }
    let map: Map<_, _> = entries(&gd.factions()["templateSlots"])
        .filter_map(|(slot, key)| {
            let (_, class, fly) = DEFAULT_PLACEHOLDERS.iter().find(|p| p.0 == slot)?;
            Some((
                key.as_str()?.to_owned(),
                json!({"slot":slot,"cls":class,"fly":fly}),
            ))
        })
        .collect();
    std::borrow::Cow::Owned(Value::Object(map))
}

fn first_half_max(gd: &GameData) -> i32 {
    let g = generation(gd);
    positive_int(
        &g["firstHalfMaxRound"],
        positive_int(&g["maxLevelCnt"], 15) / 2,
    )
}

fn entry_list(gd: &GameData) -> Vec<(&str, &Value)> {
    let mut rows: Vec<_> = entries(&gd.factions()["entries"])
        .filter_map(|(_, e)| Some((e["key"].as_str()?, e)))
        .collect();
    rows.sort_by_key(|(key, _)| *key);
    rows
}

pub fn pick_round_entry(gd: &GameData, rng: &mut Rng, ty: &str, round: i32) -> Option<Value> {
    pick_listed_entry(gd, &entry_list(gd), rng, ty, round)
}

fn pick_listed_entry(
    gd: &GameData,
    list: &[(&str, &Value)],
    rng: &mut Rng,
    ty: &str,
    round: i32,
) -> Option<Value> {
    let half = round <= first_half_max(gd);
    let candidates: Vec<_> = list
        .iter()
        .copied()
        .filter(|(key, e)| {
            e["type"] == ty
                && truthy(&e["firstHalf"]) == half
                && *key != ACLOON
                && gd.enemy(key).is_some()
                && !gd.inactive_enemies.contains(*key)
        })
        .map(|(key, e)| {
            (
                (key, e),
                if e["weight"].is_null() {
                    1.
                } else {
                    number(&e["weight"])
                },
            )
        })
        .collect();
    if candidates.is_empty() && ty != "SPECIAL" {
        return pick_listed_entry(gd, list, rng, "SPECIAL", round);
    }
    let &(key, e) = weighted_pick(rng, &candidates)?;
    let pick_key = |rng: &mut Rng, list: &Value| {
        let keys: Vec<_> = array(list)
            .iter()
            .filter_map(|v| v.as_str().or_else(|| v["key"].as_str()))
            .filter(|key| *key != ACLOON && gd.enemy(key).is_some())
            .collect();
        pick(rng, &keys).copied().map(str::to_owned)
    };
    Some(
        json!({"round":round,"type":e["type"],"key":key,"normal":pick_key(rng,&e["N"]),
        "elite":pick_key(rng,&e["E"]),"fly":e["fly"].as_bool().unwrap_or_else(|| is_fly_key(gd,key)), "firstHalf":half}),
    )
}

pub fn make_type_schedule<'a>(
    gd: &'a GameData,
    rng: &mut Rng,
    factions: &[&'a str],
) -> Vec<&'a str> {
    let g = generation(gd);
    let max = positive_int(&g["maxLevelCnt"], 15).min(256) as usize;
    let fill = g["fillType"]
        .as_str()
        .or_else(|| g["alwaysIncludedType"].as_str())
        .unwrap_or("SPECIAL");
    let mut slots = Vec::with_capacity(max);
    for &ty in factions {
        let end = (slots.len() + type_count(gd, ty) as usize).min(max);
        slots.resize(end, ty);
    }
    slots.resize(max, fill);
    shuffle(rng, &mut slots);
    slots
}

fn schedule_rng(rng: &Rng) -> Rng {
    Rng::new(derive(rng.0, "waves:schedule"))
}

pub fn setup_match_waves(gd: &GameData, rng: &mut Rng) -> Value {
    let stages: Vec<_> = array(&gd.mode()["stages"])
        .iter()
        .filter_map(|id| {
            let id = id.as_str()?;
            let s = gd.stage(id)?;
            let weight = number(&s["weight"]);
            (s["active"] != false && weight > 0.).then_some((id, weight))
        })
        .collect();
    let stage = weighted_pick(rng, &stages).copied().or_else(|| {
        entries(&gd.raw()["stages"])
            .filter(|(_, s)| truthy(&s["active"]))
            .map(|(id, _)| id.as_str())
            .min()
    });
    let types = &gd.factions()["types"];
    let n = special_type_count(gd);
    let mut chosen: Vec<_> = entries(types)
        .filter(|(_, t)| truthy(&t["involveRandom"]))
        .filter_map(|(_, t)| t["type"].as_str())
        .collect();
    chosen.sort();
    shuffle(rng, &mut chosen);
    let end = if n < 0 {
        (chosen.len() as i32 + n).max(0) as usize
    } else {
        n as usize
    };
    chosen.truncate(end);
    let boss = weighted_pick(rng, &gd.boss_weights(false)).copied();
    let hidden = gd
        .hidden_round()
        .and_then(|_| weighted_pick(rng, &gd.boss_weights(true)).copied());
    let mut srng = schedule_rng(rng);
    let type_slots = make_type_schedule(gd, &mut srng, &chosen);
    let entries = entry_list(gd);
    let mut picks = vec![None];
    for (i, ty) in type_slots.iter().enumerate() {
        picks.push(pick_listed_entry(gd, &entries, &mut srng, ty, i as i32 + 1));
    }
    json!({"stageId":stage,"factions":chosen,"bossId":boss,"hiddenBossId":hidden,"typeSlots":type_slots,"picks":picks})
}

pub fn round_pick(gd: &GameData, rng: &mut Rng, source: &Value, round: i32) -> Option<Value> {
    if let Some(picks) = source["picks"]
        .as_array()
        .or_else(|| source["schedule"]["picks"].as_array())
    {
        return picks.get(round as usize).filter(|p| !p.is_null()).cloned();
    }
    let factions = if source.is_array() {
        source
    } else {
        &source["factions"]
    };
    let g = generation(gd);
    let max = f64::from(positive_int(&g["maxLevelCnt"], 15));
    let mut pairs: Vec<_> = array(factions)
        .iter()
        .filter_map(Value::as_str)
        .map(|t| (t, f64::from(type_count(gd, t))))
        .collect();
    let used: f64 = pairs.iter().map(|p| p.1).sum();
    pairs.push((
        g["fillType"].as_str().unwrap_or("SPECIAL"),
        (max - used).max(1.),
    ));
    let ty = weighted_pick(rng, &pairs).unwrap();
    pick_round_entry(gd, rng, ty, round)
}

pub fn scale_for(gd: &GameData, round: i32) -> Value {
    gd.enemy_scale(round)
}

pub fn round_mods(scale: &Value, boss: bool) -> Value {
    let mut m = Map::new();
    for key in ["hpMul", "atkMul", "speedMul", "aspdAdd", "supplyHpMul"] {
        if (boss && matches!(key, "hpMul" | "supplyHpMul"))
            || (key == "aspdAdd" && !truthy(&scale[key]))
            || (key == "supplyHpMul" && scale[key].is_null())
        {
            continue;
        }
        if let Some(v) = scale.get(key) {
            m.insert(key.into(), v.clone());
        }
    }
    Value::Object(m)
}

pub fn class_of(gd: &GameData, key: &str) -> &'static str {
    match (
        is_fly_key(gd, key),
        gd.enemy(key).is_some_and(|e| e["rank"] == "ELITE"),
    ) {
        (true, true) => "EF",
        (true, false) => "NF",
        (false, true) => "E",
        _ => "N",
    }
}

// The gate a route starts from. The wave preview and the Duck Lord both use it.
pub fn gate_of(start: &Value, leader: Option<bool>) -> &'static str {
    let Some(row) = start[0].as_f64() else {
        return "lower";
    };
    let offset = if leader.unwrap_or(row <= 8.) { 13. } else { 6. };
    if row + offset >= 18. {
        "upper"
    } else {
        "lower"
    }
}

fn is_leader_template(tpl: &Value) -> bool {
    matches!(tpl["kind"].as_str(), Some("boss" | "hidden"))
}

fn preview_info(
    gd: &GameData,
    key: &str,
    route: &Value,
    boss: bool,
    leader: Option<bool>,
) -> Value {
    let start = route["start"].as_array().map(|s| &s[..s.len().min(2)]);
    let start = json!(start);
    json!({"gate":gate_of(&start,leader),"start":start,"fly":is_fly_key(gd,key),
        "elite":gd.enemy(key).is_some_and(|e| truthy(&e["rank"]) && e["rank"] != "NORMAL"),"boss":boss})
}

fn is_spawn(row: &Value) -> bool {
    truthy(row)
        && (!truthy(&row["action"])
            || row["action"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("SPAWN")))
}
fn action_key(row: &Value) -> &Value {
    if row["key"].is_null() {
        &row["enemyKey"]
    } else {
        &row["key"]
    }
}
fn time(row: &Value) -> f64 {
    number(&row["time"]).max(0.)
}
fn interval(row: &Value) -> f64 {
    number(&row["interval"]).max(0.)
}
fn window(row: &Value) -> f64 {
    f64::from(positive_int(&row["count"], 1)) * interval(row)
}

fn template_spawns(
    gd: &GameData,
    tpl: &Value,
    round: i32,
    pick: Option<&Value>,
) -> (Vec<Value>, Vec<Value>) {
    let scale = scale_for(gd, round);
    let ph = placeholder_map(gd);
    let routes = &tpl["routes"];
    let leader = is_leader_template(tpl);
    let mut spawns = Vec::new();
    let mut actions = Vec::new();
    for (i, s) in array(&tpl["spawns"])
        .iter()
        .enumerate()
        .filter(|(_, s)| is_spawn(s))
    {
        let Some(key0) = action_key(s).as_str().filter(|key| *key != ACLOON) else {
            continue;
        };
        let tag = &s["tag"];
        let is_boss = tag == "boss";
        let is_part = tag == "part";
        let n = int(&s["count"]).unwrap_or(1).clamp(1, MAX_ACTION_UNITS);
        let interval = interval(s);
        let time = time(s);
        let route = int(&s["routeIndex"]).unwrap_or(0);
        let window = f64::from(n) * interval;
        let (mut key, mut count, mut step) = (key0, n, interval);
        if !is_boss
            && !is_part
            && let Some(p) = ph.get(key0).filter(|p| truthy(p))
        {
            let field = match p["cls"].as_str() {
                Some("special") => "key",
                Some("elite") => "elite",
                _ => "normal",
            };
            // A template enemy the round's result cannot replace (no result, no attribute row, or the other
            // movement class) stays in the wave as an invalid action. It spawns nothing; its time and route still
            // host bounties.
            let new_key = pick
                .and_then(|pick| pick[field].as_str())
                .filter(|key| gd.enemy(key).is_some() && is_fly_key(gd, key) == truthy(&p["fly"]));
            let Some(new_key) = new_key else {
                actions.push(json!({"index":i,"key":null,"tplKey":key0,"slot":p.get("slot").filter(|v| !v.is_null()).unwrap_or(&s["slot"]),
                    "time":time,"count":0,"tplCount":n,"window":window,"routeIndex":route,"valid":false,"server":false}));
                continue;
            };
            count = replaced_count(gd, key0, n, new_key);
            step = (window / f64::from(count)).max(MIN_ACTION_INTERVAL_RATIO * window);
            key = new_key;
        }
        if gd.enemy(key).is_none() {
            continue;
        }
        let mut mods = round_mods(&scale, is_boss);
        mods["slot"] = if truthy(&s["slot"]) {
            s["slot"].clone()
        } else {
            json!(class_of(gd, key))
        };
        let mut spec = json!({"time":time,"enemyKey":key,"routeIndex":route,"count":count,
            "interval":if count > 1 {step} else {0.},"mods":mods,"actionIndex":i,
            "preview":preview_info(gd,key,&routes[route as usize],is_boss,Some(leader))});
        if truthy(tag) {
            spec["tag"] = tag.clone();
        }
        if truthy(&s["unharmful"]) || is_part {
            spec["countInTotal"] = json!(false);
        }
        spawns.push(spec);
        actions.push(json!({"index":i,"key":key,"tplKey":key0,"slot":s["slot"],
            "time":time,"count":count,"tplCount":n,"window":window,"routeIndex":route,"valid":true,"server":!is_boss && !truthy(&s["group"])}));
    }
    (spawns, actions)
}

fn entries_view(gd: &GameData, pick: Option<&Value>) -> Value {
    let mut out = json!({"ground":null,"fly":null});
    let Some(p) = pick else {
        return out;
    };
    let key = p["key"].as_str().unwrap_or_default();
    let e = &gd.factions()["entries"][key];
    let mut view = if truthy(e) {
        e.clone()
    } else {
        json!({"key":key,"type":p["type"],"firstHalf":p["firstHalf"]})
    };
    view["pick"] = p.clone();
    out[if truthy(&p["fly"]) { "fly" } else { "ground" }] = view;
    out
}

/// Round data shared by checkpoints: JSON, waves, or both once each has been asked for. A mutable edit is made on the
/// JSON and invalidates the waves.
#[derive(Clone)]
pub struct RoundWaves(std::sync::Arc<WaveData>);

#[derive(Clone)]
struct WaveData {
    raw: std::sync::OnceLock<Value>,
    parsed: std::sync::OnceLock<Vec<Result<std::sync::Arc<Wave>, String>>>,
}

impl From<Value> for RoundWaves {
    fn from(raw: Value) -> Self {
        Self(std::sync::Arc::new(WaveData {
            raw: raw.into(),
            parsed: Default::default(),
        }))
    }
}

impl From<Wave> for RoundWaves {
    fn from(wave: Wave) -> Self {
        Self(std::sync::Arc::new(WaveData {
            raw: Default::default(),
            parsed: vec![Ok(std::sync::Arc::new(wave))].into(),
        }))
    }
}

impl serde::Serialize for RoundWaves {
    fn serialize<S: serde::Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(out)
    }
}

impl std::ops::Deref for RoundWaves {
    type Target = Value;
    fn deref(&self) -> &Value {
        self.0.raw.get_or_init(|| json!(**self.parsed(0).expect("a planned wave")))
    }
}

impl std::ops::DerefMut for RoundWaves {
    fn deref_mut(&mut self) -> &mut Value {
        let _: &Value = self;
        let data = std::sync::Arc::make_mut(&mut self.0);
        data.parsed.take();
        data.raw.get_mut().unwrap()
    }
}

impl RoundWaves {
    pub fn is_null(&self) -> bool {
        self.0.raw.get().is_some_and(Value::is_null)
    }

    pub(crate) fn parsed(&self, group: usize) -> Result<&std::sync::Arc<Wave>, &str> {
        let waves = self.0.parsed.get_or_init(|| {
            let parse = |raw: &Value| {
                <Wave as serde::Deserialize>::deserialize(raw)
                    .map(std::sync::Arc::new)
                    .map_err(|e| e.to_string())
            };
            match self.as_array() {
                Some(groups) => groups.iter().map(|g| parse(&g["wave"])).collect(),
                None => vec![parse(self)],
            }
        });
        waves
            .get(group)
            .ok_or("missing wave")?
            .as_ref()
            .map_err(String::as_str)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wave {
    pub template_id: Option<String>,
    pub spawns: Vec<Value>,
    pub routes: Vec<Value>,
    pub extra_routes: Vec<Value>,
    #[serde(deserialize_with = "wave_time_limit")]
    pub time_limit: f64,
    pub overrides: Value,
    pub pick: Option<Value>,
    pub entries: Value,
    pub actions: Vec<Value>,
}

fn wave_time_limit<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    use serde::Deserialize;
    let v = Value::deserialize(d)?;
    if let Some(n) = v.as_f64() {
        Ok(n)
    } else if v.is_null() || v["$number"] == "Infinity" {
        Ok(f64::INFINITY)
    } else {
        Err(serde::de::Error::custom("expected numeric wave time limit"))
    }
}

pub fn build_normal_wave(gd: &GameData, rng: &mut Rng, factions: &Value, round: i32) -> Wave {
    let template = gd.round_cfg(round).and_then(|r| r["template"].as_str());
    make_wave(
        gd,
        rng,
        factions,
        round,
        template,
        gd.combat_time_limit(round),
        None,
    )
}

/// The wave template of leader `boss_id` in `round`. A round that lists no leader templates has none (its
/// wave is empty). A round that lists some but none for this leader is an error, since any other
/// template would bring another leader's escorts.
pub fn boss_template<'a>(
    gd: &'a GameData,
    round: i32,
    boss_id: &str,
) -> Result<Option<&'a str>, String> {
    let map = &gd.round_cfg(round).unwrap_or(&Value::Null)["bossTemplates"];
    let listed = |v: &'a Value| v.as_str().filter(|s| !s.is_empty());
    match listed(&map[boss_id]) {
        Some(template) if gd.wave(template).is_some() => Ok(Some(template)),
        Some(template) => Err(format!(
            "round {round} boss wave template {template:?} not found in waves"
        )),
        None if entries(map).any(|(_, v)| listed(v).is_some()) => Err(format!(
            "round {round} has no wave template for leader {boss_id:?}"
        )),
        None => Ok(None),
    }
}

pub fn build_boss_wave(
    gd: &GameData,
    rng: &mut Rng,
    factions: &Value,
    round: i32,
    boss_id: &str,
    solo: bool,
) -> Result<Wave, String> {
    let template = boss_template(gd, round, boss_id)?;
    let single = template
        .filter(|s| solo && !s.ends_with("_s"))
        .map(|s| format!("{s}_s"));
    let paired = template
        .filter(|_| !solo)
        .and_then(|s| s.strip_suffix("_s"));
    let template = single
        .as_deref()
        .filter(|s| gd.wave(s).is_some())
        .or(paired.filter(|s| gd.wave(s).is_some()))
        .or(template);
    // A lone co-op seat uses the solo routes but the co-op overrides.
    let own = template
        .filter(|_| !gd.is_solo())
        .and_then(|s| s.strip_suffix("_s"))
        .and_then(|s| gd.wave(s))
        .map(|w| &w["overrides"])
        .filter(|v| v.is_object() || v.is_array());
    Ok(make_wave(
        gd,
        rng,
        factions,
        round,
        template,
        f64::INFINITY,
        own,
    ))
}

fn make_wave(
    gd: &GameData,
    rng: &mut Rng,
    factions: &Value,
    round: i32,
    template: Option<&str>,
    time_limit: f64,
    overrides: Option<&Value>,
) -> Wave {
    let tpl = template.and_then(|s| gd.wave(s));
    let pick = tpl.and_then(|_| round_pick(gd, rng, factions, round));
    let tpl = tpl.unwrap_or(&Value::Null);
    let (spawns, actions) = template_spawns(gd, tpl, round, pick.as_ref());
    let entries = entries_view(gd, pick.as_ref());
    let overrides = overrides.unwrap_or(&tpl["overrides"]);
    Wave {
        template_id: template.map(str::to_owned),
        spawns,
        routes: array(&tpl["routes"]).to_vec(),
        extra_routes: array(&tpl["extraRoutes"]).to_vec(),
        time_limit,
        pick,
        entries,
        actions,
        overrides: if overrides.is_object() || overrides.is_array() {
            overrides.clone()
        } else {
            json!({})
        },
    }
}

fn motion_ok(route: &Value, fly: bool) -> bool {
    truthy(route)
        && if fly {
            route["motion"] == "FLY"
        } else {
            route["motion"] != "FLY" && route["motion"] != "E_NUM"
        }
}
pub(crate) fn side_ok(route: &Value, side: Option<&str>) -> bool {
    let col = if route["end"].is_array() {
        route["end"].get(1).map_or(f64::NAN, number)
    } else {
        f64::NAN
    };
    match side {
        Some("R") => col > BOSS_MID_COL,
        Some("L") => col < BOSS_MID_COL,
        _ => true,
    }
}
pub fn route_by_motion(routes: &[Value], fly: bool, side: Option<&str>) -> i32 {
    routes
        .iter()
        .position(|r| motion_ok(r, fly) && side_ok(r, side))
        .or_else(|| routes.iter().position(|r| motion_ok(r, fly)))
        .unwrap_or(0) as i32
}

fn host_action<'a>(
    gd: &'a GameData,
    wave: &Wave,
    fly: bool,
    token: bool,
) -> Option<(usize, &'a Value)> {
    let tpl = gd.wave(wave.template_id.as_deref()?)?;
    let list = array(&tpl["spawns"]);
    let want = &gd.factions()["templateSlots"][match (token, fly) {
        (true, true) => "TF",
        (true, false) => "T",
        (false, true) => "NF",
        (false, false) => "N",
    }];
    let mut valid = list.iter().enumerate().filter(|(_, s)| is_spawn(s));
    let first = valid.next()?;
    if action_key(first.1) == want {
        return Some(first);
    }
    valid.find(|(_, s)| action_key(s) == want).or(Some(first))
}

pub fn bounty_spawns(
    gd: &GameData,
    round: i32,
    wave: &Wave,
    bounties: &[Value],
    player: &str,
    side: Option<&str>,
) -> Vec<Value> {
    bounty_plan(gd, round, wave, bounties, player, side).0
}

struct Run<T> {
    value: T,
    start: usize,
    len: usize,
}
fn runs_of<T: Copy + Eq>(list: &[T]) -> Vec<Run<T>> {
    let mut out: Vec<Run<T>> = Vec::new();
    for (start, &value) in list.iter().enumerate() {
        if let Some(last) = out.last_mut().filter(|last| last.value == value) {
            last.len += 1;
        } else {
            out.push(Run {
                value,
                start,
                len: 1,
            });
        }
    }
    out
}
struct Retime {
    time: f64,
    step: f64,
    runs: Vec<Run<Option<usize>>>,
}

fn bounty_plan(
    gd: &GameData,
    round: i32,
    wave: &Wave,
    bounties: &[Value],
    player: &str,
    side: Option<&str>,
) -> (Vec<Value>, std::collections::BTreeMap<usize, Retime>) {
    let scale = scale_for(gd, round);
    let routes = &wave.routes;
    let leader = is_leader_template(
        wave.template_id
            .as_deref()
            .and_then(|id| gd.wave(id))
            .unwrap_or(&Value::Null),
    );
    let mut groups: Vec<(_, Vec<_>)> = Vec::new();
    for (i, bounty) in bounties.iter().enumerate() {
        let c = &bounty["card"];
        let Some(key) = c["enemyKey"].as_str().filter(|key| gd.enemy(key).is_some()) else {
            continue;
        };
        let host = host_action(gd, wave, is_fly_key(gd, key), false);
        let count = int(&c["count"]).unwrap_or(1).clamp(1, 20) as usize;
        let item = (i, count);
        if let Some((_, items)) = groups.iter_mut().find(|(h, _)| *h == host) {
            items.push(item);
        } else {
            groups.push((host, vec![item]));
        }
    }
    let mut specs = Vec::new();
    let mut retime = std::collections::BTreeMap::new();
    for (host, items) in groups {
        let idx = host.map(|(i, _)| i);
        let hs = host.map(|(_, s)| s);
        let time = hs.map_or(4., time);
        let window = hs.map_or(0., window);
        let act = idx
            .and_then(|i| {
                wave.actions
                    .iter()
                    .find(|a| int(&a["index"]) == Some(i as i32))
            })
            .filter(|a| truthy(&a["valid"]) && a["server"] != false);
        let own = act
            .and_then(|a| int(&a["count"]))
            .unwrap_or(0)
            .clamp(0, MAX_ACTION_UNITS) as usize;
        let total: usize = items.iter().map(|p| p.1).sum();
        let mut list = vec![None; own];
        for (i, index) in items
            .into_iter()
            .flat_map(|(index, n)| std::iter::repeat_n(index, n))
            .enumerate()
        {
            if own == 0 {
                list.push(Some(index));
            } else {
                list.insert((i + 1) * list.len() / (total + 1), Some(index));
            }
        }
        let step = if window > 0. {
            (window / list.len() as f64).max(MIN_ACTION_INTERVAL_RATIO * window)
        } else {
            0.
        };
        let mut own_runs = Vec::new();
        for run in runs_of(&list) {
            let Some(i) = run.value else {
                own_runs.push(run);
                continue;
            };
            let b = &bounties[i];
            let c = &b["card"];
            let key = c["enemyKey"].as_str().unwrap();
            let fly = is_fly_key(gd, key);
            let preferred = hs.and_then(|s| int(&s["routeIndex"])).filter(|&i| {
                routes
                    .get(i as usize)
                    .is_some_and(|r| motion_ok(r, fly) && side_ok(r, side))
            });
            let route = preferred.unwrap_or_else(|| route_by_motion(routes, fly, side));
            let mut mods = round_mods(&scale, false);
            mods["slot"] = json!(class_of(gd, key));
            if let Some(id) = b.get("id") {
                mods["bountyId"] = id.clone();
            }
            let mut spec = json!({"time":time + run.start as f64 * step,"enemyKey":key,"routeIndex":route,
                "count":run.len,"interval":if run.len>1 {step} else {0.},"mods":mods,"tag":"bounty","ownerPlayerId":player,
                "preview":preview_info(gd,key,routes.get(route as usize).unwrap_or(&Value::Null),false,Some(leader))});
            if let Some(i) = idx {
                spec["actionIndex"] = json!(i);
            }
            let coins = number(&c["coin"]);
            if c["payout"] != "perfect" && coins > 0. {
                spec["bounty"] = json!({"coins":coins.trunc(),"ownerPlayerId":player});
            }
            specs.push(spec);
        }
        if let Some(i) = idx.filter(|_| own > 0) {
            retime.insert(
                i,
                Retime {
                    time,
                    step,
                    runs: own_runs,
                },
            );
        }
    }
    (specs, retime)
}

pub fn with_bounties(
    gd: &GameData,
    round: i32,
    wave: &Wave,
    bounties: &[Value],
    player: &str,
    side: Option<&str>,
) -> Vec<Value> {
    let (specs, retime) = bounty_plan(gd, round, wave, bounties, player, side);
    let mut out = Vec::new();
    for s in &wave.spawns {
        let rt = int(&s["actionIndex"])
            .filter(|_| s["tag"] != "bounty")
            .and_then(|i| retime.get(&(i as usize)));
        if let Some(rt) = rt {
            for run in &rt.runs {
                let mut s = s.clone();
                s["time"] = json!(rt.time + run.start as f64 * rt.step);
                s["count"] = json!(run.len);
                s["interval"] = json!(if run.len > 1 { rt.step } else { 0. });
                out.push(s);
            }
        } else {
            out.push(s.clone());
        }
    }
    out.extend(specs);
    out
}

/// A leader field's spawns, with each seat's `(bounties, playerId)` in pairing order. With one seat the
/// bounties go into their host actions as in a normal field. A paired field adds each seat's bounties on
/// its own half.
pub fn boss_field_spawns(
    gd: &GameData,
    round: i32,
    wave: &Wave,
    seats: &[(&[Value], &str)],
) -> Vec<Value> {
    if let [(bounties, player)] = seats {
        return with_bounties(gd, round, wave, bounties, player, Some("L"));
    }
    let mut spawns = wave.spawns.clone();
    for (j, (bounties, player)) in seats.iter().enumerate() {
        let side = if j == 0 { "L" } else { "R" };
        spawns.extend(bounty_spawns(gd, round, wave, bounties, player, Some(side)));
    }
    spawns
}

pub(crate) fn visible_spawn(s: &Value) -> bool {
    s["enemyKey"].is_string() && s["tag"] != "part"
}

pub(crate) fn preview_spawns<'a>(spawns: impl Iterator<Item = &'a Value>) -> Vec<Value> {
    let mut out = Vec::new();
    for s in spawns.filter(|s| visible_spawn(s)) {
        let boss = s["tag"] == "boss";
        let bounty = s["tag"] == "bounty";
        let tag = if boss || bounty {
            &s["tag"]
        } else {
            &Value::Null
        };
        let pv = &s["preview"];
        let mut row = json!({"enemyKey":s["enemyKey"],"count":number(&s["count"]).trunc().max(1.),
            "gate":if pv["gate"]=="upper" {"upper"} else {"lower"},"t":time(s),"fly":truthy(&pv["fly"]),
            "elite":boss || truthy(&pv["elite"]),"boss":boss,"source":if bounty {"bounty"} else {"wave"},"tag":tag});
        let start = array(&pv["start"]);
        if boss && start.len() >= 2 && start.iter().all(Value::is_number) {
            row["start"] = json!(&start[..2]);
        }
        out.push(row);
    }
    out.sort_by(|a, b| num(&a["t"], 0.).total_cmp(&num(&b["t"], 0.)));
    out
}

pub fn build_unite_wave(gd: &GameData, leaked: &[Value], helpers: i32, _time_limit: f64) -> Value {
    let unite = gd.unite();
    let template_id = unite["templates"][helpers.to_string()]
        .as_str()
        .filter(|s| !s.is_empty());
    let tpl = template_id
        .and_then(|id| gd.wave(id))
        .unwrap_or(&Value::Null);
    let routes = array(&tpl["routes"]);
    let list = array(&tpl["spawns"]);
    let ts = &gd.factions()["templateSlots"];
    struct HostGroup<'a> {
        index: Option<usize>,
        fly: bool,
        owners: Vec<(&'a Value, Vec<&'a Value>)>,
    }
    let mut groups: Vec<HostGroup> = Vec::new();
    for l in leaked {
        let Some((key, rec)) = l["enemyKey"]
            .as_str()
            .and_then(|key| gd.enemy(key).map(|rec| (key, rec)))
        else {
            continue;
        };
        let fly = is_fly_key(gd, key);
        let token = l["isToken"] == true || rec["tokenOnly"] == true;
        let want = &ts[match (token, fly) {
            (true, true) => "TF",
            (true, false) => "T",
            (false, true) => "NF",
            _ => "N",
        }];
        let idx = list
            .iter()
            .position(|s| is_spawn(s) && action_key(s) == want)
            .or_else(|| (!list.is_empty()).then_some(0));
        let group = if let Some(i) = groups.iter().position(|g| g.index == idx) {
            i
        } else {
            groups.push(HostGroup {
                index: idx,
                fly,
                owners: Vec::new(),
            });
            groups.len() - 1
        };
        let owners = &mut groups[group].owners;
        let empty = json!("");
        let owner = &l["sourcePlayerId"];
        let normalized = |v| if v == &Value::Null { &empty } else { v };
        if let Some((_, units)) = owners
            .iter_mut()
            .find(|(o, _)| normalized(*o) == normalized(owner))
        {
            units.push(l);
        } else {
            owners.push((owner, vec![l]));
        }
    }
    let mut spawns = Vec::new();
    for HostGroup {
        index: idx,
        fly,
        owners,
    } in groups
    {
        let a = idx.map(|idx| &list[idx]).filter(|a| truthy(a));
        let time = a.map_or(3., time);
        let window = a.map_or(40., window);
        let most = owners
            .iter()
            .map(|(_, units)| units.len())
            .max()
            .unwrap_or(1);
        let step = (window / most as f64)
            .max(MIN_ACTION_INTERVAL_RATIO * window)
            .min(UNITE_MAX_UNIT_STEP);
        let route = a
            .and_then(|a| int(&a["routeIndex"]))
            .unwrap_or_else(|| route_by_motion(routes, fly, None));
        let route = if (route as usize) < routes.len() {
            route
        } else {
            0
        };
        for (k, (_, units)) in owners.into_iter().enumerate() {
            let start = time + k as f64 * UNITE_OWNER_STEP;
            for (i, l) in units.into_iter().enumerate() {
                let key = l["enemyKey"].as_str().unwrap();
                let mut spec = json!({"time":start+i as f64*step,"enemyKey":key,"routeIndex":route,"count":1,"interval":0,
                    "mods":if truthy(&l["mods"]) { l["mods"].clone() } else { json!({"slot":class_of(gd,key)}) },
                    "preview":preview_info(gd,key,routes.get(route as usize).unwrap_or(&Value::Null),false,None)});
                if let Some(id) = l.get("sourcePlayerId") {
                    spec["sourcePlayerId"] = id.clone();
                }
                if let Some(idx) = idx {
                    spec["actionIndex"] = json!(idx);
                }
                if number(&l["bounty"]["coins"]) > 0. {
                    spec["bounty"] = json!({"coins":l["bounty"]["coins"]});
                    if let Some(owner) = l["bounty"]
                        .get("ownerPlayerId")
                        .filter(|id| !id.is_null())
                        .or_else(|| l.get("sourcePlayerId"))
                    {
                        spec["bounty"]["ownerPlayerId"] = owner.clone();
                    }
                }
                if l["tag"] == "bounty" {
                    spec["tag"] = json!("bounty");
                }
                spawns.push(spec);
            }
        }
    }
    spawns.sort_by(|a, b| time(a).total_cmp(&time(b)));
    json!({"templateId":template_id,"spawns":spawns,"routes":routes})
}

#[cfg(test)]
#[test]
fn parsed_wave_edits_are_local_to_the_checkpoint() {
    let raw = json!({"templateId":null,"spawns":[],"routes":[],"extraRoutes":[],
        "timeLimit":30,"overrides":{},"pick":null,"entries":{},"actions":[]});
    let original: RoundWaves = raw.clone().into();
    let mut checkpoint = original.clone();
    assert_eq!(original.parsed(0).unwrap().time_limit, 30.);
    checkpoint["timeLimit"] = json!(45);
    assert_eq!(checkpoint.parsed(0).unwrap().time_limit, 45.);
    assert_eq!(original.parsed(0).unwrap().time_limit, 30.);
    assert_eq!(json!(original), raw);
}

#[cfg(test)]
#[test]
fn a_leader_without_a_template_in_the_round_is_refused() {
    let gd = GameData::new(
        std::sync::Arc::new(json!({
            "waves": {
                "h07_10": {"routes": [], "spawns": []},
                "h08_01_s": {"routes": [], "spawns": []},
                "h08_06": {"routes": [], "spawns": []}
            },
            "config": {"modes": {"m": {"rounds": {
                "3": {},
                "14": {"bossTemplates": {"boss_1": "h07_01", "boss_13": "h07_10"}},
                "15": {"bossTemplates": {"boss_8": "h08_01", "boss_16": "h08_06"}}
            }}}}
        })),
        "m",
    );
    assert_eq!(boss_template(&gd, 14, "boss_13"), Ok(Some("h07_10")));
    // A plain leader's id is refused in the hidden round, which has its own templates.
    assert!(boss_template(&gd, 15, "boss_13").is_err());
    assert!(boss_template(&gd, 15, "").is_err());
    assert!(boss_template(&gd, 15, "boss_8").is_err());
    // A round that lists no leader templates has no wave to refuse.
    assert_eq!(boss_template(&gd, 3, "boss_13"), Ok(None));
    let mut rng = Rng::new(1);
    assert!(build_boss_wave(&gd, &mut rng, &json!({}), 15, "boss_13", true).is_err());
    assert!(build_boss_wave(&gd, &mut rng, &json!({}), 15, "boss_8", true).is_err());
    assert!(build_boss_wave(&gd, &mut rng, &json!({}), 15, "boss_8", false).is_err());
    let none_wave = build_boss_wave(&gd, &mut rng, &json!({}), 3, "boss_13", true).unwrap();
    assert!(none_wave.template_id.is_none());
    let wave = build_boss_wave(&gd, &mut rng, &json!({}), 15, "boss_16", true).unwrap();
    assert_eq!(wave.template_id.as_deref(), Some("h08_06"));
}

#[cfg(test)]
#[test]
fn an_unreplaced_template_enemy_is_an_invalid_action_that_still_hosts_bounties() {
    // A template enemy is invalid when there is no result for its slot class, no attribute row, or the
    // result has the other movement class. The action keeps its place in the wave.
    let walker = |hp: f64| json!({"stats":{"maxHp":hp,"atk":100,"def":0,"res":0,"motion":"WALK"},"isFlyEnemy":false});
    let gd = GameData::new(
        std::sync::Arc::new(json!({
            "enemies": {"tpl_n": walker(1000.), "tpl_e": walker(3000.), "grunt": walker(1000.), "crow":
                {"stats":{"maxHp":500,"atk":100,"def":0,"res":0,"motion":"FLY"},"isFlyEnemy":true}},
            "factions": {"templateSlots": {"N": "tpl_n", "E": "tpl_e"}},
            "waves": {"w": {"routes": [{"start":[9,5],"end":[9,2]}], "spawns": [
                {"key":"tpl_n","time":2,"count":3,"interval":2,"routeIndex":0},
                {"key":"tpl_e","time":5,"count":1,"interval":0,"routeIndex":0}]}},
            "config": {"modes": {"m": {"rounds": {"1": {}}}}}
        })),
        "m",
    );
    let wave_with = |pick: Value| {
        let source = json!({"picks": [null, pick]});
        make_wave(&gd, &mut Rng::new(1), &source, 1, Some("w"), 30., None)
    };
    let invalid = |w: &Wave, i: i32| {
        let a = w
            .actions
            .iter()
            .find(|a| int(&a["index"]) == Some(i))
            .unwrap();
        a["valid"] == false && a["server"] == false && a["count"] == 0 && a["key"].is_null()
    };
    // A ground normal and no elite: N is replaced, E is not spawned.
    let w = wave_with(json!({"normal":"grunt","elite":null}));
    assert_eq!(
        w.spawns
            .iter()
            .map(|s| s["enemyKey"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["grunt"]
    );
    assert!(invalid(&w, 1));
    // The elite is a flyer for a ground slot, or not an enemy at all.
    for elite in ["crow", "missing"] {
        let w = wave_with(json!({"normal":"grunt","elite":elite}));
        assert_eq!(w.spawns.len(), 1, "{elite}");
        assert!(invalid(&w, 1), "{elite}");
    }
    // No result for the round: neither template enemy spawns.
    let w = wave_with(Value::Null);
    assert!(w.spawns.is_empty());
    assert!(invalid(&w, 0) && invalid(&w, 1));
    // The invalid N action still hosts a ground bounty at its own time.
    let bounty = json!({"id":"b","card":{"enemyKey":"grunt","count":1,"coin":1,"payout":"kill"}});
    let spawns = with_bounties(&gd, 1, &w, &[bounty], "p", None);
    assert_eq!(spawns.len(), 1);
    assert_eq!(
        (spawns[0]["tag"].as_str(), spawns[0]["time"].as_f64()),
        (Some("bounty"), Some(2.))
    );
}
