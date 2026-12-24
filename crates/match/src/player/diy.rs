use crate::{
    array, entries,
    gamedata::{GameData, compose_unit_record, status_key},
    int,
    player_state::PlayerState,
    pool::SharedPool,
    positive_int,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiyPick {
    pub char_id: String,
    pub skill_index: i32,
    pub uni_equip_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub cap: i32,
    pub left: i32,
    pub tier: i32,
    pub shop_level: i32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct DiyStock {
    pub entries: Vec<(String, Entry)>,
}

impl DiyStock {
    pub fn has(&self, id: &str) -> bool {
        self.entries.iter().any(|(key, _)| key == id)
    }
    pub fn cap(&self, id: &str) -> i32 {
        self.entries
            .iter()
            .find(|(key, _)| key == id)
            .map_or(0, |(_, e)| e.cap)
    }
    pub fn left(&self, id: &str) -> i32 {
        self.entries
            .iter()
            .find(|(key, _)| key == id)
            .map_or(0, |(_, e)| e.left.max(0))
    }

    pub fn take(&mut self, id: &str, n: i32, overdraw: bool) -> i32 {
        let Some((_, e)) = self.entries.iter_mut().find(|(key, _)| key == id && n > 0) else {
            return 0;
        };
        let taken = if overdraw { n } else { n.min(e.left.max(0)) };
        e.left -= taken;
        taken
    }

    pub fn give(&mut self, id: &str, n: i32) -> i32 {
        let Some((_, e)) = self.entries.iter_mut().find(|(key, _)| key == id && n > 0) else {
            return 0;
        };
        let given = n.min(e.cap - e.left);
        e.left += given;
        given
    }

    pub fn snapshot(&self) -> BTreeMap<&str, i32> {
        self.entries
            .iter()
            .map(|(id, e)| (id.as_str(), e.left.max(0)))
            .collect()
    }
}

pub enum CopyPool<'a> {
    Diy(&'a mut DiyStock),
    Shared(&'a mut SharedPool),
}
impl CopyPool<'_> {
    pub fn take(&mut self, id: &str, n: i32, overdraw: bool) -> i32 {
        match self {
            Self::Diy(s) => s.take(id, n, overdraw),
            Self::Shared(s) => s.take(id, n, overdraw),
        }
    }

    pub fn give(&mut self, id: &str, n: i32) -> i32 {
        match self {
            Self::Diy(s) => s.give(id, n),
            Self::Shared(s) => s.give(id, n),
        }
    }
}

fn data(gd: &GameData) -> &Value {
    &gd.raw()["backups"]["diy"]
}

fn unit_form<'a>(unit: &'a Value, record: &Value) -> Option<&'a Value> {
    unit["forms"].get(status_key(&record["status"]))
}

pub(crate) fn is_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

fn is_diy_module(m: &Value) -> bool {
    m["uniEquipId"].is_string()
        && !["ISW-", "SO-", "RA-"]
            .iter()
            .any(|p| m["typeName"].as_str().unwrap_or_default().starts_with(p))
}

fn check_diy_pick(gd: &GameData, base: &str, input: &Value) -> Option<(DiyPick, bool)> {
    let slot = data(gd)["slots"].get(base)?;
    let tier = slot["tier"].as_i64()?.to_string();
    let id = input["charId"].as_str().filter(|s| is_id(s))?;
    let proto = array(&data(gd)["prototypes"][&tier]).contains(&json!(id));
    if !proto && !array(&data(gd)["ownedPool"]).contains(&json!(id)) {
        return None;
    }
    let unit = &gd.raw()["backups"]["units"][id];
    let normal = unit_form(unit, gd.chess(base)?)?;
    let elite = unit_form(unit, gd.chess(slot["goldenId"].as_str()?)?)?;
    let locked = &data(gd)["locked"][&tier][id];
    let wanted = int(&input["skillIndex"]);
    let wanted_mod = input["uniEquipId"].as_str();
    let (skill, module) = if proto {
        let skill = int(&locked["skillIndex"])?;
        let module = locked["uniEquipId"].as_str();
        if wanted.is_some_and(|n| n != skill) || wanted_mod.is_some_and(|m| Some(m) != module) {
            return None;
        }
        (skill, module)
    } else {
        (wanted?, wanted_mod.filter(|m| *m != "none"))
    };
    if ![normal, elite].into_iter().all(|f| {
        array(&f["skills"])
            .iter()
            .any(|s| int(&s["index"]) == Some(skill))
    }) {
        return None;
    }
    if let Some(mid) = module {
        let m = array(&elite["modules"])
            .iter()
            .find(|m| m["uniEquipId"] == mid)?;
        if !is_diy_module(m) {
            return None;
        }
    }
    Some((
        DiyPick {
            char_id: id.into(),
            skill_index: skill,
            uni_equip_id: module.map(str::to_owned),
        },
        proto,
    ))
}

pub fn diy_record(gd: &GameData, id: &str, pick: &DiyPick, proto: bool) -> Option<Value> {
    let slot = gd.chess(id).filter(|r| r["isDiy"] == true)?;
    let unit = gd.raw()["backups"]["units"].get(&pick.char_id)?;
    let form = unit_form(unit, slot)?;
    let mut rec = compose_unit_record(slot, &json!(pick), unit, form);
    if rec["skill"].is_null() {
        return None;
    }
    let bonds = &data(gd)["operators"][&pick.char_id]["bonds"];
    if bonds.is_array() {
        rec["bonds"] = bonds.clone();
    }
    rec["diyFor"] = json!(gd.base_id_of(id));
    if proto {
        rec["diyProto"] = json!(true);
    }
    Some(rec)
}

impl PlayerState {
    pub fn set_diy(&mut self, gd: &GameData, picks: &Value) -> bool {
        let Some(picks) = picks.as_object().filter(|p| p.len() <= 12) else {
            return false;
        };
        if picks.iter().any(|(id, p)| {
            !is_id(id)
                || !p.is_object()
                || p.as_object().is_some_and(|entry| {
                    entry
                        .keys()
                        .any(|k| !matches!(k.as_str(), "charId" | "skillIndex" | "uniEquipId"))
                })
                || (!p.is_null()
                    && (!p["charId"].as_str().is_some_and(is_id)
                        || (!p["skillIndex"].is_null()
                            && !int(&p["skillIndex"]).is_some_and(|n| (0..=9).contains(&n)))
                        || (!p["uniEquipId"].is_null()
                            && !p["uniEquipId"].as_str().is_some_and(is_id))))
        }) {
            return false;
        }
        let mut kept = Map::new();
        let mut records = BTreeMap::new();
        let mut chars = BTreeSet::new();
        for (base, slot) in entries(&data(gd)["slots"]) {
            let Some(input) = picks.get(base) else {
                continue;
            };
            let Some((pick, proto)) = check_diy_pick(gd, base, input) else {
                continue;
            };
            if chars.contains(&pick.char_id) {
                continue;
            }
            let Some(golden) = slot["goldenId"].as_str() else {
                continue;
            };
            let Some(normal_rec) = diy_record(gd, base, &pick, proto) else {
                continue;
            };
            let Some(golden_rec) = diy_record(gd, golden, &pick, proto) else {
                continue;
            };
            chars.insert(pick.char_id.clone());
            records.insert(base.clone(), normal_rec);
            records.insert(golden.into(), golden_rec);
            kept.insert(base.clone(), json!(pick));
        }
        // An invalid slot, duplicate character or unsupported skill is an input error.
        // Never silently play a subset of the submitted roster.
        if kept.len() != picks.len() {
            return false;
        }
        self.diy = kept.into();
        self.diy_records = records.into();
        true
    }

    pub fn build_diy_stock(&self, gd: &GameData, off: &BTreeSet<&str>) -> (DiyStock, Vec<String>) {
        let mut stock = DiyStock::default();
        let mut banned = Vec::new();
        let limits = gd.diy_bring_limits().is_some();
        for base in self.diy.keys() {
            let Some(rec) = self.diy_records.get(base) else {
                continue;
            };
            if gd.bonds_exclude(rec, off) {
                banned.push(base.clone());
                continue;
            }
            if limits && self.diy_bring.as_ref().is_none_or(|b| !b.contains(base)) {
                continue;
            }
            let cap = gd.pool_copies(base);
            let tier = gd.tier_of(base);
            if cap > 0 {
                stock.entries.push((
                    base.clone(),
                    Entry {
                        cap,
                        left: cap,
                        tier,
                        shop_level: positive_int(&data(gd)["slots"][base]["shopLevel"], tier),
                    },
                ));
            }
        }
        (stock, banned)
    }

    pub fn init_diy_stock(&mut self, gd: &GameData, off: &BTreeSet<&str>) {
        (self.diy_stock, self.diy_banned) = self.build_diy_stock(gd, off);
    }

    pub fn chess<'a>(&'a self, gd: &'a GameData, id: &str) -> Option<&'a Value> {
        self.diy_records.get(id).or_else(|| gd.chess(id))
    }

    pub fn token<'a>(&self, gd: &'a GameData, id: &str) -> Option<&'a Value> {
        gd.token(id).or_else(|| {
            (!self.diy_records.is_empty())
                .then(|| gd.raw()["backups"]["tokens"].get(id))
                .flatten()
        })
    }

    pub fn diy_pick_of(&self, id: &str) -> Option<DiyPick> {
        let base = self.diy_records.get(id)?["diyFor"].as_str()?;
        serde_json::from_value(self.diy.get(base)?.clone()).ok()
    }

    pub fn pool_of<'a>(&'a mut self, shared: &'a mut SharedPool, base: &str) -> CopyPool<'a> {
        if self.diy_stock.has(base) {
            CopyPool::Diy(&mut self.diy_stock)
        } else {
            CopyPool::Shared(shared)
        }
    }

    pub fn diy_roll_entries(&self) -> Option<Vec<&(String, Entry)>> {
        let entries: Vec<_> = self
            .diy_stock
            .entries
            .iter()
            .filter(|(_, e)| e.left > 0 && self.shop.level >= e.shop_level)
            .collect();
        (!entries.is_empty()).then_some(entries)
    }

    pub fn diy_stock_entries(&self) -> Option<Vec<&(String, Entry)>> {
        let entries: Vec<_> = self
            .diy_stock
            .entries
            .iter()
            .filter(|(_, e)| e.left > 0)
            .collect();
        (!entries.is_empty()).then_some(entries)
    }

    pub fn placeable_tokens(&self, gd: &GameData, id: &str, loadout: &Value) -> Vec<Value> {
        let Some(rec) = self.diy_records.get(id) else {
            return gd.placeable_tokens(id, int(&loadout["skillIndex"]));
        };
        let owner = format!(
            "{}@{}",
            rec["charId"].as_str().unwrap_or_default(),
            status_key(&rec["status"])
        );
        array(&rec["tokens"])
            .iter()
            .filter_map(|tid| {
                let t = gd.raw()["backups"]["tokens"].get(tid.as_str()?)?;
                if t["kind"] != "summon" || t["placeable"] != true {
                    return None;
                }
                let mut variant = t["variants"][&owner].clone();
                let potential = int(&loadout["potential"])
                    .filter(|n| (1..=6).contains(n))
                    .unwrap_or(6);
                for rank in (potential - 1..5).rev() {
                    let patches = variant["potDown"][rank.to_string()].clone();
                    for (path, val) in entries(&patches) {
                        let path = path.replace('.', "/");
                        let ptr = format!("/{path}");
                        if let Some(dst) = variant.pointer_mut(&ptr) {
                            *dst = val.clone();
                        }
                    }
                }
                let alt = int(&loadout["skillIndex"]).and_then(|n| {
                    variant["bySkill"]
                        .get(n.to_string())
                        .or_else(|| variant["bySkill"].get(n as usize))
                });
                let sources = alt
                    .map(|v| &v["sources"])
                    .filter(|v| v.is_array())
                    .unwrap_or(&variant["sources"]);
                if variant.is_object()
                    && !array(sources).iter().any(|s| s == "talent" || s == "skill")
                {
                    return None;
                }
                let vm = rec["module"]["id"]
                    .as_str()
                    .filter(|_| rec["module"]["active"] == true)
                    .and_then(|id| variant["byModule"].get(id))
                    .unwrap_or(&Value::Null);
                let count = positive_int(
                    &vm["stats"]["deployLimit"],
                    positive_int(
                        &variant["stats"]["deployLimit"],
                        positive_int(&t["deployLimit"], 1),
                    ),
                )
                .min(9);
                Some(json!({"tokenId":tid,"count":count}))
            })
            .collect()
    }
}
