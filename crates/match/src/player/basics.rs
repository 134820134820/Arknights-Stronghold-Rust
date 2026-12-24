use super::{common::TEMP_SIZE, diy::is_id, pieces::Stow};
use crate::{
    array,
    board::{DeployMap, parse_key},
    entries,
    gamedata::GameData,
    int,
    player_state::{Piece, PieceKind, PlayerState},
    truthy,
};
use serde_json::{Map, Value, json};
use std::{borrow::Cow, collections::BTreeSet};

struct LoadoutOptions<'a> {
    skills: Vec<i32>,
    default_skill: Option<i32>,
    modules: Vec<&'a str>,
    default_module: Option<&'a str>,
}

// The skills and modules a piece may choose from.
fn loadout_options<'a>(base: &Value, golden: Option<&'a Value>) -> LoadoutOptions<'a> {
    let skills = |r: &Value| {
        let mut entries: Vec<_> = array(&r["skills"])
            .iter()
            .filter_map(|s| int(&s["index"]))
            .filter(|i| (0..=9).contains(i))
            .collect();
        if entries.is_empty() {
            entries.extend(int(&r["skill"]["index"]));
        }
        entries.sort_unstable();
        entries.dedup();
        entries
    };
    let mut common = skills(base);
    if let Some(g) = golden.map(skills).filter(|g| !g.is_empty()) {
        common.retain(|n| g.contains(n));
    }
    let wanted = array(&base["skills"])
        .iter()
        .find(|s| truthy(&s["isDefault"]))
        .and_then(|s| int(&s["index"]))
        .or_else(|| int(&base["skill"]["index"]));
    let default_skill = wanted
        .filter(|i| common.contains(i))
        .or_else(|| common.first().copied())
        .or(wanted);
    let mut modules = Vec::new();
    let mut default_module = None;
    if let Some(g) = golden {
        if let Some(rows) = g["modules"].as_array() {
            modules.extend(
                rows.iter()
                    .filter_map(|m| m["uniEquipId"].as_str())
                    .filter(|id| is_id(id) && *id != "none"),
            );
            default_module = rows
                .iter()
                .find(|m| truthy(&m["isDefault"]) && m["uniEquipId"].as_str().is_some_and(is_id))
                .and_then(|m| m["uniEquipId"].as_str());
        } else if truthy(&g["module"]["active"]) {
            modules.extend(g["module"]["id"].as_str().filter(|id| is_id(id)));
        }
        default_module = default_module
            .or_else(|| {
                g["module"]["id"]
                    .as_str()
                    .filter(|id| truthy(&g["module"]["active"]) && modules.contains(id))
            })
            .or(Some("none"));
        modules.push("none");
    }
    LoadoutOptions {
        skills: common,
        default_skill,
        modules,
        default_module,
    }
}

fn loadout_target(rec: &Value) -> bool {
    rec.is_object()
        && !truthy(&rec["isGolden"])
        && rec["visible"] != false
        && !truthy(&rec["isHidden"])
        && !truthy(&rec["isDiy"])
        && (!truthy(&rec["baseId"]) || rec["baseId"] == rec["chessId"])
}

impl PlayerState {
    pub fn deploy_cap(&self, gd: &GameData) -> i32 {
        (gd.deploy_cap() + self.deploy_cap_bonus)
            .max(self.deploy_cap_min)
            .max(1)
    }
    pub fn deploy_count(&self) -> i32 {
        self.board
            .iter()
            .filter(|(_, p)| p.kind == PieceKind::Chess)
            .count() as i32
    }
    pub fn temp_due(&self, uid: u64) -> f64 {
        let bar = self.temp.iter().take(TEMP_SIZE).flatten();
        if bar.into_iter().any(|p| p.uid == uid) {
            return f64::INFINITY;
        }
        f64::from(
            self.temp_due
                .iter()
                .find(|(key, _)| *key == uid)
                .map_or(self.preps_ended, |(_, n)| *n),
        )
    }

    fn temp_due_now(&self, prep: bool) -> i32 {
        self.preps_ended + i32::from(prep && self.ready)
    }

    pub fn put_temp(&mut self, i: usize, p: Piece, prep: bool) {
        let uid = p.uid;
        if i >= self.temp.len() {
            self.temp.resize_with(i + 1, || None);
        }
        self.temp[i] = Some(p);
        if i < TEMP_SIZE {
            self.temp_due.retain(|(key, _)| *key != uid);
        } else {
            self.set_temp_due(uid, self.temp_due_now(prep));
        }
    }

    pub(crate) fn set_temp_due(&mut self, uid: u64, due: i32) {
        if let Some((_, n)) = self.temp_due.iter_mut().find(|(key, _)| *key == uid) {
            *n = due;
        } else {
            self.temp_due.push((uid, due));
        }
    }

    pub fn invalidate_deploy_map(&mut self) {
        self.legality_stale = true;
    }

    pub fn evict_illegal(
        &mut self,
        gd: &GameData,
        map: &DeployMap,
        round: i32,
        prep: bool,
    ) -> usize {
        self.legality_stale = false;
        let mut moved = 0;
        for kind in [PieceKind::Chess, PieceKind::Token] {
            let illegal: Vec<_> = self
                .board_order()
                .into_iter()
                .filter(|(key, p)| {
                    p.kind == kind
                        && parse_key(key)
                            .is_none_or(|tile| !self.legal(gd, map, round, p, tile, None))
                })
                .map(|(_, p)| p.uid)
                .collect();
            for uid in illegal {
                let Some(p) = self.find(uid).and_then(|l| self.detach(l)) else {
                    continue;
                };
                if kind == PieceKind::Chess {
                    let _ = self.stow(p, prep, Stow::default());
                    self.remove_tokens_of(uid);
                } else {
                    self.recall_token(p, prep);
                }
                moved += 1;
            }
        }
        moved
    }

    pub(crate) fn set_loadout(&mut self, gd: &GameData, loadout: &Value, ops: &Value) -> bool {
        if (!loadout.is_null() && !loadout.is_object()) || (!ops.is_null() && !ops.is_object()) {
            return false;
        }
        let mut normalized_ops = Map::new();
        {
            let mut n = 0;
            for (id, e) in entries(ops) {
                if !e.as_object().is_some_and(|obj| {
                    !obj.is_empty()
                        && obj.iter().all(|(k, v)| {
                            matches!(k.as_str(), "potential" | "cultivate") && v.is_i64()
                        })
                }) {
                    return false;
                }
                let potential = int(&e["potential"]);
                let cultivate = int(&e["cultivate"]);
                if e.get("potential").is_some() && potential.is_none()
                    || e.get("cultivate").is_some() && cultivate.is_none()
                {
                    return false;
                }
                n += 1;
                let potential = potential.unwrap_or(6);
                let cultivate = cultivate.unwrap_or(3);
                if n > 256
                    || !is_id(id)
                    || !(1..=6).contains(&potential)
                    || !(0..=3).contains(&cultivate)
                    || !(array(&gd.raw()["backups"]["diy"]["ownedPool"])
                        .iter()
                        .any(|c| c == id)
                        || entries(&gd.raw()["chess"])
                            .any(|(_, c)| c["charId"] == *id && loadout_target(c)))
                {
                    return false;
                }
                if potential != 6 || cultivate != 3 {
                    normalized_ops.insert(
                        id.clone(),
                        json!({"potential":potential,"cultivate":cultivate}),
                    );
                }
            }
        }
        let mut out = Map::new();
        let mut n = 0;
        for (id, e) in entries(loadout) {
            if !e.as_object().is_some_and(|obj| {
                !obj.is_empty()
                    && obj.iter().all(|(k, v)| match k.as_str() {
                        "skill" => v.is_i64() && int(v).is_some(),
                        "module" => v.is_string(),
                        _ => false,
                    })
            }) {
                return false;
            }
            let skill = int(&e["skill"]);
            let module = e["module"].as_str();
            if skill.is_none() && module.is_none() {
                continue;
            }
            n += 1;
            let Some(base) = gd.chess(id).filter(|c| loadout_target(c)) else {
                return false;
            };
            let golden = base["goldenId"].as_str().and_then(|id| gd.chess(id));
            let options = loadout_options(base, golden);
            let skill = skill.or(options.default_skill);
            let module = module.or(options.default_module);
            if n > 160
                || !is_id(id)
                || !skill.is_some_and(|i| options.skills.contains(&i))
                || module.is_some_and(|m| !options.modules.contains(&m))
            {
                return false;
            }
            out.shift_remove(id);
            if skill != options.default_skill || module != options.default_module {
                out.insert(id.clone(), json!({"skill":skill,"module":module}));
            }
        }
        self.loadout = out.into();
        self.ops = normalized_ops.into();
        true
    }

    pub fn set_not_owned(&mut self, gd: &GameData, ids: &Value) -> bool {
        let Some(ids) = ids
            .as_array()
            .filter(|ids| ids.len() <= 160 && ids.iter().all(|id| id.as_str().is_some_and(is_id)))
        else {
            return false;
        };
        let n = ids.len();
        let ids: BTreeSet<_> = ids.iter().filter_map(Value::as_str).collect();
        if n != ids.len() {
            return false;
        }
        if !ids.iter().all(|&id| {
            gd.chess(id).is_some_and(|c| {
                c["chessId"] == id && !truthy(&c["isGolden"]) && !truthy(&c["isDiy"])
            }) && gd.stand_in(id).is_some()
        }) {
            return false;
        }
        self.stand_ins = ids.into_iter().map(str::to_owned).collect();
        true
    }

    pub fn fields_stand_in(&self, gd: &GameData, rec: &Value) -> bool {
        let Some(id) = rec["chessId"].as_str() else {
            return false;
        };
        let base = rec["baseId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        self.stand_ins.iter().any(|s| s == base) && gd.stand_in(id).is_some()
    }

    pub fn field_record<'a>(&'a self, gd: &'a GameData, rec: &'a Value) -> Cow<'a, Value> {
        if self.fields_stand_in(gd, rec)
            && let Some(standin) = rec["chessId"].as_str().and_then(|id| gd.stand_in(id))
        {
            return Cow::Owned(standin);
        }
        if rec["isDiy"] == true
            && rec["diyFor"].is_null()
            && let Some(composed) = rec["chessId"]
                .as_str()
                .and_then(|id| self.diy_records.get(id))
        {
            return Cow::Borrowed(composed);
        }
        Cow::Borrowed(rec)
    }

    pub fn cultivation_for_char_id(&self, char_id: &str) -> (i32, i32) {
        let ops = self.ops.get(char_id).unwrap_or(&Value::Null);
        (
            int(&ops["potential"]).unwrap_or(6),
            int(&ops["cultivate"]).unwrap_or(3),
        )
    }

    pub fn cultivation_for(&self, gd: &GameData, rec: &Value) -> Option<(i32, i32)> {
        if self.fields_stand_in(gd, rec) {
            return None;
        }
        let rec = self.field_record(gd, rec);
        if truthy(&rec["diyProto"]) || truthy(&rec["standInFor"]) {
            return None;
        }
        let id = rec["charId"].as_str().filter(|id| !id.is_empty())?;
        Some(self.cultivation_for_char_id(id))
    }

    pub fn loadout_for(&self, gd: &GameData, rec: &Value) -> Value {
        let (potential, cultivate) = self.cultivation_for(gd, rec).unzip();
        let stand_in = self.fields_stand_in(gd, rec);
        let rec = self.field_record(gd, rec);
        let base_id = rec["baseId"]
            .as_str()
            .or(rec["chessId"].as_str())
            .unwrap_or_default();
        let lookup = |id: &str| {
            if stand_in {
                gd.stand_in(id)
                    .map(Cow::Owned)
                    .or_else(|| gd.chess(id).map(Cow::Borrowed))
            } else {
                self.chess(gd, id).map(Cow::Borrowed)
            }
        };
        let elite = rec["isGolden"] == true;
        let base = if elite {
            lookup(base_id).unwrap_or(Cow::Borrowed(rec.as_ref()))
        } else {
            Cow::Borrowed(rec.as_ref())
        };
        let golden = if elite {
            Some(Cow::Borrowed(rec.as_ref()))
        } else {
            base["goldenId"].as_str().and_then(lookup)
        };
        let options = loadout_options(&base, golden.as_deref());
        let entry = self
            .loadout
            .get(base_id)
            .filter(|_| !stand_in)
            .unwrap_or(&Value::Null);
        let skill = int(&entry["skill"])
            .filter(|n| options.skills.contains(n))
            .or(options.default_skill);
        let module = elite
            .then(|| {
                entry["module"]
                    .as_str()
                    .filter(|m| options.modules.contains(m))
                    .or(options.default_module)
            })
            .flatten();
        json!({"skillIndex":skill,"moduleId":module,"potential":potential,"cultivate":cultivate})
    }
}
