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
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, OnceLock, RwLock},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoxRule {
    pub potential: i32,
    pub cultivate: i32,
    pub cultivate_range: Option<(i32, i32)>,
}

#[derive(Clone, Debug, Default)]
pub struct BoxProfile {
    pub by_rarity: BTreeMap<i32, BoxRule>,
    pub overrides: BTreeMap<String, BoxRule>,
}

fn parse_box_rule(v: &Value, label: &str) -> Result<BoxRule, String> {
    let potential = int(&v["potential"])
        .filter(|n| (1..=6).contains(n))
        .ok_or_else(|| format!("box_profile {label}: invalid potential"))?;
    let cultivate = int(&v["cultivate"])
        .filter(|n| (0..=3).contains(n))
        .ok_or_else(|| format!("box_profile {label}: invalid cultivate"))?;
    let cultivate_range = match v.get("cultivate_range") {
        None | Some(Value::Null) => None,
        Some(Value::Array(arr)) if arr.len() == 2 => {
            let lo = int(&arr[0])
                .filter(|n| (0..=3).contains(n))
                .ok_or_else(|| format!("box_profile {label}: invalid cultivate_range[0]"))?;
            let hi = int(&arr[1])
                .filter(|n| (0..=3).contains(n) && *n >= lo)
                .ok_or_else(|| format!("box_profile {label}: invalid cultivate_range[1]"))?;
            Some((lo, hi))
        }
        _ => {
            return Err(format!(
                "box_profile {label}: cultivate_range must be [lo, hi]"
            ));
        }
    };
    Ok(BoxRule {
        potential,
        cultivate,
        cultivate_range,
    })
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn hash_char_seed(seed: u64, char_id: &str) -> u64 {
    let mut h = seed ^ 0x517c_c1b7_2722_0a95;
    for &b in char_id.as_bytes() {
        h = splitmix64(h ^ u64::from(b));
    }
    splitmix64(h)
}

impl BoxProfile {
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let root = v
            .as_object()
            .ok_or_else(|| "box_profile: root must be a JSON object".to_string())?;
        let mut by_rarity = BTreeMap::new();
        if let Some(raw) = root.get("by_rarity").filter(|x| !x.is_null()) {
            let map = raw
                .as_object()
                .ok_or_else(|| "box_profile by_rarity: must be a JSON object".to_string())?;
            for (k, entry) in map {
                let r: i32 = k
                    .parse()
                    .map_err(|_| format!("box_profile by_rarity: invalid rarity {k:?}"))?;
                by_rarity.insert(r, parse_box_rule(entry, &format!("by_rarity.{k}"))?);
            }
        }
        let mut overrides = BTreeMap::new();
        if let Some(raw) = root.get("overrides").filter(|x| !x.is_null()) {
            let map = raw
                .as_object()
                .ok_or_else(|| "box_profile overrides: must be a JSON object".to_string())?;
            for (k, entry) in map {
                overrides.insert(k.clone(), parse_box_rule(entry, &format!("overrides.{k}"))?);
            }
        }
        Ok(Self {
            by_rarity,
            overrides,
        })
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let v: Value =
            serde_json::from_str(&raw).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_json(&v)
    }

    pub fn resolve(
        &self,
        char_id: &str,
        rarity: Option<i32>,
        jitter_seed: Option<u64>,
    ) -> Option<(i32, i32)> {
        let rule = self
            .overrides
            .get(char_id)
            .or_else(|| rarity.and_then(|r| self.by_rarity.get(&r)))?;
        let cult = match (jitter_seed, rule.cultivate_range) {
            (Some(seed), Some((lo, hi))) if hi > lo => {
                let span = (hi - lo + 1) as u64;
                lo + (hash_char_seed(seed, char_id) % span) as i32
            }
            _ => rule.cultivate,
        };
        Some((rule.potential, cult))
    }
}

fn box_profile_slot() -> &'static RwLock<Option<Arc<BoxProfile>>> {
    static SLOT: OnceLock<RwLock<Option<Arc<BoxProfile>>>> = OnceLock::new();
    SLOT.get_or_init(|| RwLock::new(None))
}

pub fn set_default_box_profile(profile: Option<Arc<BoxProfile>>) {
    if let Ok(mut guard) = box_profile_slot().write() {
        *guard = profile;
    }
}

pub fn box_profile_active() -> bool {
    box_profile_slot()
        .read()
        .ok()
        .is_some_and(|guard| guard.is_some())
}

pub fn custom_cultivation_active(ps: &PlayerState) -> bool {
    box_profile_active()
        || !ps.ops.is_empty()
        || std::env::var_os("SIMCORE_DEFAULT_POTENTIAL").is_some()
        || std::env::var_os("SIMCORE_DEFAULT_CULTIVATE").is_some()
}

pub fn load_box_profile_from_env(fallback_dir: Option<&Path>) -> Result<(), String> {
    load_box_profile_from_env_paths(&[fallback_dir])
}

pub fn load_box_profile_from_env_paths(dirs: &[Option<&Path>]) -> Result<(), String> {
    let spec = match std::env::var("SIMCORE_BOX_PROFILE") {
        Ok(s) => s.trim().to_owned(),
        Err(_) => {
            set_default_box_profile(None);
            return Ok(());
        }
    };
    if spec.is_empty() || matches!(spec.as_str(), "off" | "0" | "none") {
        set_default_box_profile(None);
        return Ok(());
    }
    let path = if matches!(spec.as_str(), "auto" | "1") {
        let mut found = None;
        for dir in dirs.iter().flatten() {
            let candidate = dir.join("box_profile.json");
            if candidate.is_file() {
                found = Some(candidate);
                break;
            }
        }
        found.ok_or_else(|| {
            let tried: Vec<_> = dirs
                .iter()
                .flatten()
                .map(|d| d.join("box_profile.json").display().to_string())
                .collect();
            format!(
                "SIMCORE_BOX_PROFILE=auto could not find box_profile.json (tried: {})",
                if tried.is_empty() {
                    "<none>".into()
                } else {
                    tried.join(", ")
                }
            )
        })?
    } else {
        Path::new(&spec).to_path_buf()
    };
    let profile = Arc::new(BoxProfile::load(&path)?);
    set_default_box_profile(Some(profile));
    Ok(())
}

const CULTIVATE_EFFECTS: [&str; 4] = [
    "aceffect_char_1",
    "aceffect_char_2",
    "aceffect_char_3",
    "aceffect_char_4",
];

/// Return `(max_hp_mul, atk_mul, def_mul)` from `aceffect_char_1..4` for `cultivate` in `0..=3`.
pub fn cultivation_multipliers(gd: &GameData, cultivate: i32) -> (f64, f64, f64) {
    let buff = usize::try_from(cultivate)
        .ok()
        .and_then(|c| CULTIVATE_EFFECTS.get(c))
        .and_then(|id| gd.effect(id))
        .and_then(|e| {
            array(&e["buffs"])
                .iter()
                .find(|b| b["key"] == "char_attribute_mul")
        });
    let mul = |stat: &str| {
        buff.and_then(|b| b["bb"][stat].as_f64())
            .filter(|n| n.is_finite() && *n > 0.)
            .unwrap_or(1.)
    };
    (mul("max_hp"), mul("atk"), mul("def"))
}

const POT_DOWN_RANKS: [&str; 5] = ["0", "1", "2", "3", "4"];

/// Apply `potDown` (from full potential 6 down to `potential`) and cultivation multiplier to a stat.
pub fn effective_chess_stat(
    combat: &Value,
    field: &str,
    pot_key: &str,
    potential: i32,
    cult_mul: f64,
) -> Option<f64> {
    let mut val = combat["stats"][field].as_f64()?;
    if (1..6).contains(&potential)
        && let Some(pot_down) = combat.get("potDown").and_then(Value::as_object)
    {
        for rank in (potential as usize - 1..5).rev() {
            if let Some(v) = pot_down
                .get(POT_DOWN_RANKS[rank])
                .and_then(|p| p.get(pot_key))
                .and_then(Value::as_f64)
            {
                val = v;
            }
        }
    }
    Some(val * cult_mul)
}

fn box_jitter_enabled() -> bool {
    matches!(
        std::env::var("SIMCORE_BOX_JITTER").ok().as_deref(),
        Some("1") | Some("true") | Some("TRUE") | Some("on")
    )
}

fn env_default_potential() -> i32 {
    std::env::var("SIMCORE_DEFAULT_POTENTIAL")
        .ok()
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|n| (1..=6).contains(n))
        .unwrap_or(6)
}

fn env_default_cultivate() -> i32 {
    std::env::var("SIMCORE_DEFAULT_CULTIVATE")
        .ok()
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|n| (0..=3).contains(n))
        .unwrap_or(3)
}

struct LoadoutOptions<'a> {
    skills: Vec<i32>,
    default_skill: Option<i32>,
    modules: Vec<&'a str>,
    default_module: Option<&'a str>,
}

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
    pub fn is_human_active(&self) -> bool {
        !self.left
    }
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
    pub fn equip_hand(&self, gd: &GameData) -> bool {
        gd.config()["version"]["rules"]["equipHand"] == true
    }
    pub fn temp_empty(&self, gd: &GameData) -> bool {
        self.temp
            .iter()
            .skip(if self.equip_hand(gd) { TEMP_SIZE } else { 0 })
            .all(Option::is_none)
    }

    pub fn temp_due(&self, gd: &GameData, uid: u64) -> f64 {
        if self.equip_hand(gd)
            && self
                .temp
                .iter()
                .take(TEMP_SIZE)
                .flatten()
                .any(|p| p.uid == uid)
        {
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

    pub fn put_temp(&mut self, gd: &GameData, i: usize, p: Piece, prep: bool) {
        let uid = p.uid;
        if i >= self.temp.len() {
            self.temp.resize_with(i + 1, || None);
        }
        self.temp[i] = Some(p);
        if self.equip_hand(gd) && i < TEMP_SIZE {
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
                    let _ = self.stow(gd, p, prep, Stow::default());
                    self.remove_tokens_of(uid);
                } else {
                    let _ = self.return_token(gd, p, None, true, prep);
                }
                moved += 1;
            }
        }
        moved
    }

    pub fn set_loadout(
        &mut self,
        gd: &GameData,
        loadout: &Value,
        ops: Option<&Value>,
        merge: bool,
    ) -> bool {
        let mut normalized_ops = Map::new();
        if let Some(ops) = ops {
            let mut n = 0;
            for (id, e) in entries(ops) {
                let potential = int(&e["potential"]);
                let cultivate = int(&e["cultivate"]);
                if potential.is_none() && cultivate.is_none() {
                    continue;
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
        let mut out = if merge {
            self.loadout.clone()
        } else {
            Map::new()
        };
        let mut n = 0;
        for (id, e) in entries(loadout) {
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
        self.loadout = out;
        if let Some(ops) = ops {
            if merge {
                for (id, _) in entries(ops) {
                    self.ops.shift_remove(id);
                }
                self.ops.extend(normalized_ops);
            } else {
                self.ops = normalized_ops;
            }
        }
        true
    }

    pub fn set_not_owned(&mut self, gd: &GameData, ids: &Value) -> bool {
        let Some(ids) = ids
            .as_array()
            .filter(|ids| ids.len() <= 160 && ids.iter().all(|id| id.as_str().is_some_and(is_id)))
        else {
            return false;
        };
        self.stand_ins = ids
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| {
                gd.chess(id).is_some_and(|c| {
                    c["chessId"] == *id && !truthy(&c["isGolden"]) && !truthy(&c["isDiy"])
                }) && gd.stand_in(id).is_some()
            })
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        self.stand_in_set = self.stand_ins.clone();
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
        self.stand_in_set.iter().any(|s| s == base) && gd.stand_in(id).is_some()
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

    pub fn cultivation_for_char_id(&self, char_id: &str, rarity: Option<i32>) -> (i32, i32) {
        let ops = self.ops.get(char_id).unwrap_or(&Value::Null);
        let explicit_pot = int(&ops["potential"]).filter(|n| (1..=6).contains(n));
        let explicit_cult = int(&ops["cultivate"]).filter(|n| (0..=3).contains(n));
        if let (Some(p), Some(c)) = (explicit_pot, explicit_cult) {
            return (p, c);
        }
        let profile_pair = box_profile_slot().read().ok().and_then(|guard| {
            guard.as_ref().and_then(|profile| {
                let jitter = (box_jitter_enabled() && self.box_seed != 0).then_some(self.box_seed);
                profile.resolve(char_id, rarity, jitter)
            })
        });
        let (def_pot, def_cult) =
            profile_pair.unwrap_or_else(|| (env_default_potential(), env_default_cultivate()));
        (
            explicit_pot.unwrap_or(def_pot),
            explicit_cult.unwrap_or(def_cult),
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
        Some(self.cultivation_for_char_id(id, int(&rec["rarity"])))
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

#[cfg(test)]
mod box_profile_tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn box_profile_resolves_tiers_welfare_and_deterministic_jitter() {
        let fixture = json!({
            "by_rarity": {
                "4": { "potential": 6, "cultivate": 0 },
                "5": { "potential": 5, "cultivate": 0 },
                "6": { "potential": 1, "cultivate": 0, "cultivate_range": [0, 1] }
            },
            "overrides": {
                "char_test_5_full":  { "potential": 6, "cultivate": 0 },
                "char_test_5_mid":   { "potential": 6, "cultivate": 1, "cultivate_range": [0, 1] },
                "char_test_6_high":  { "potential": 1, "cultivate": 3 },
                "char_test_6_max":   { "potential": 6, "cultivate": 3 },
                "char_test_6_mid":   { "potential": 1, "cultivate": 1, "cultivate_range": [0, 2] },
                "char_test_6_mid_p": { "potential": 6, "cultivate": 1, "cultivate_range": [0, 2] },
                "char_test_6_low_p": { "potential": 6, "cultivate": 0, "cultivate_range": [0, 1] },
                "char_test_6_fixed": { "potential": 6, "cultivate": 0 }
            }
        });
        let prof = BoxProfile::from_json(&fixture).expect("parse box_profile fixture");

        // 4★: pot=6, cult=0, never jittered
        assert_eq!(
            prof.resolve("char_test_4_default", Some(4), None),
            Some((6, 0))
        );
        assert_eq!(
            prof.resolve("char_test_4_default", Some(4), Some(12345)),
            Some((6, 0))
        );

        // 5★ regular and overrides
        assert_eq!(
            prof.resolve("char_test_5_default", Some(5), None),
            Some((5, 0))
        );
        assert_eq!(
            prof.resolve("char_test_5_full", Some(5), None),
            Some((6, 0))
        );
        assert_eq!(prof.resolve("char_test_5_mid", Some(5), None), Some((6, 1)));

        // 6★ locked cult=3 and max-pot override
        assert_eq!(
            prof.resolve("char_test_6_high", Some(6), None),
            Some((1, 3))
        );
        assert_eq!(
            prof.resolve("char_test_6_high", Some(6), Some(999)),
            Some((1, 3))
        );
        assert_eq!(prof.resolve("char_test_6_max", Some(6), None), Some((6, 3)));

        // 6★ mid-tier (base cult=1, jitter [0, 2])
        assert_eq!(prof.resolve("char_test_6_mid", Some(6), None), Some((1, 1)));
        assert_eq!(
            prof.resolve("char_test_6_mid_p", Some(6), None),
            Some((6, 1))
        );
        let mut seen_b = BTreeSet::new();
        for seed in 1..=200 {
            let (p, c) = prof
                .resolve("char_test_6_mid", Some(6), Some(seed))
                .unwrap();
            assert_eq!(p, 1);
            assert!((0..=2).contains(&c));
            assert_eq!(
                prof.resolve("char_test_6_mid", Some(6), Some(seed)),
                Some((p, c))
            );
            seen_b.insert(c);
        }
        assert_eq!(seen_b, BTreeSet::from([0, 1, 2]));

        // 6★ default rarity fallback (base cult=0, jitter [0, 1]) & fixed override
        assert_eq!(
            prof.resolve("char_test_6_default", Some(6), None),
            Some((1, 0))
        );
        assert_eq!(
            prof.resolve("char_test_6_low_p", Some(6), None),
            Some((6, 0))
        );
        assert_eq!(
            prof.resolve("char_test_6_fixed", Some(6), Some(999)),
            Some((6, 0))
        );
        let mut seen_c = BTreeSet::new();
        for seed in 1..=200 {
            let (p, c) = prof
                .resolve("char_test_6_default", Some(6), Some(seed))
                .unwrap();
            assert_eq!(p, 1);
            assert!((0..=1).contains(&c));
            seen_c.insert(c);
        }
        assert_eq!(seen_c, BTreeSet::from([0, 1]));

        // Verify potDown + cultivate effective_chess_stat calculation
        let sample = json!({
            "stats": { "maxHp": 2000.0, "atk": 500.0, "def": 400.0 },
            "potDown": { "2": { "stats.atk": 460.0 }, "4": { "stats.atk": 480.0 } }
        });
        assert_eq!(
            effective_chess_stat(&sample, "atk", "stats.atk", 6, 1.0),
            Some(500.0)
        );
        assert_eq!(
            effective_chess_stat(&sample, "atk", "stats.atk", 5, 1.0),
            Some(480.0)
        );
        assert_eq!(
            effective_chess_stat(&sample, "atk", "stats.atk", 1, 1.1),
            Some(460.0 * 1.1)
        );
        assert_eq!(
            effective_chess_stat(&sample, "maxHp", "stats.maxHp", 1, 1.05),
            Some(2000.0 * 1.05)
        );
    }

    #[test]
    fn box_profile_rejects_malformed_structure() {
        assert!(
            BoxProfile::from_json(&json!([]))
                .unwrap_err()
                .contains("root")
        );
        assert!(
            BoxProfile::from_json(&json!({"by_rarity": []}))
                .unwrap_err()
                .contains("by_rarity")
        );
        assert!(
            BoxProfile::from_json(&json!({"overrides": 123}))
                .unwrap_err()
                .contains("overrides")
        );
        assert!(BoxProfile::from_json(&json!({})).is_ok());
    }
}
