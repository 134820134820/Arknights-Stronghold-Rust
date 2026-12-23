use crate::{
    array,
    band_commands::params_of,
    int,
    match_state::Match,
    num, pick, shuffle, truthy,
    waves::{gate_of, side_ok},
};
use serde_json::{Map, Value, json};
use simcore_model::rng::{Rng, derive};
use std::collections::BTreeMap;

fn duck_params(m: &Match, ps: &crate::player_state::PlayerState) -> Option<Map<String, Value>> {
    let record = if let Some(effect) = ps.command["currentEffectId"].as_str() {
        m.gd.effect(effect)?
    } else {
        m.gd.band(ps.band_id.as_deref()?)?
    };
    array(&record["buffs"])
        .iter()
        .find(|b| b["key"] == "round_start_all_player_change_enemy_2")
        .map(params_of)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Action {
    Index(i32),
    Position(usize),
}

fn own_spawns(spawns: &[Value]) -> impl Iterator<Item = (usize, &Value)> {
    spawns
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.is_null() && !matches!(s["tag"].as_str(), Some("bounty" | "duck")))
}

fn action(s: &Value, position: usize) -> Action {
    int(&s["actionIndex"]).map_or(Action::Position(position), Action::Index)
}

fn count(s: &Value) -> usize {
    int(&s["count"]).unwrap_or(1).max(1) as usize
}

fn spawn_time(s: &Value, unit: usize) -> f64 {
    num(&s["time"], 0.) + unit as f64 * num(&s["interval"], 0.)
}

fn duck_picks(
    m: &Match,
    seat: usize,
    ev: &Value,
    params: &Map<String, Value>,
) -> Option<(Vec<(Action, usize)>, String)> {
    let player = &m.players[seat].player_id;
    let round = m.state.round;
    let seed = |suffix: &str| Rng::new(derive(m.state.seed, &format!("meta:duck:{round}{suffix}")));
    let mut rng = seed("");
    let mut type_rng = seed(&format!(":{player}"));
    let ducks: Vec<_> = params
        .get("enemylist")?
        .as_str()?
        .split(',')
        .map(str::trim)
        .filter(|key| m.gd.enemy(key).is_some())
        .collect();
    if ducks.is_empty() {
        return None;
    }
    let lo = params.get("min").map_or(0, |v| int(v).unwrap_or(0)).max(0);
    let hi = params
        .get("max")
        .map_or(lo, |v| int(v).unwrap_or(lo))
        .max(lo);
    let want = lo as usize + (rng.draw() * f64::from(hi - lo + 1)) as usize;
    if want == 0 {
        return None;
    }
    let base = ev["waveSpawns"]
        .as_array()
        .or_else(|| ev["spawns"].as_array())?;
    let side = ev["side"].as_str();
    let leader = ev["kind"] != "normal";
    let routes = array(&ev["routes"]);
    let route = |s: &Value| {
        s["routeIndex"]
            .as_u64()
            .and_then(|i| routes.get(i as usize))
            .unwrap_or(&Value::Null)
    };
    let mut seen = BTreeMap::new();
    let mut units = Vec::new();
    for (pos, (i, s)) in own_spawns(base).enumerate() {
        let a = action(s, pos);
        let n = count(s);
        let previous = seen.entry(a).or_insert(0);
        let first = *previous;
        *previous += n;
        if matches!(s["tag"].as_str(), Some("boss" | "part")) || !side_ok(route(s), side) {
            continue;
        }
        units.extend((0..n).map(|j| (i, a, first + j, spawn_time(s, j))));
    }
    units.sort_by(|a, b| {
        a.3.total_cmp(&b.3)
            .then_with(|| a.0.cmp(&b.0))
            .then_with(|| a.2.cmp(&b.2))
    });
    let last = units.len().saturating_sub(1).max(1) as f64;
    let w0 = params.get("minweight").map_or(0., |v| num(v, 0.));
    let w1 = params.get("maxweight").map_or(1., |v| num(v, 1.));
    let mut candidates = units
        .into_iter()
        .enumerate()
        .filter_map(|(j, (i, a, k, _))| {
            let s = &base[i];
            let e = m.gd.enemy(s["enemyKey"].as_str()?)?;
            let frac = j as f64 / last;
            // The window bounds get a small tolerance for rounding.
            (!truthy(&s["tag"])
                && s["countInTotal"] != false
                && e["rank"] != "BOSS"
                && !truthy(&e["notCountInTotal"])
                && e["stats"]["motion"] != "FLY"
                && frac >= w0 - 1e-9
                && frac <= w1 + 1e-9
                && gate_of(&route(s)["start"], Some(leader)) == "lower")
                .then_some((a, k))
        })
        .collect::<Vec<_>>();
    shuffle(&mut rng, &mut candidates);
    candidates.truncate(want);
    if candidates.is_empty() {
        return None;
    }
    Some((candidates, pick(&mut type_rng, &ducks)?.to_string()))
}

fn apply_duck_picks(spawns: &mut Vec<Value>, picks: &[(Action, usize)], key: &str, owner: &str) {
    let mut normal = Vec::new();
    let mut ducks = Vec::new();
    let mut seen = BTreeMap::new();
    let mut pos = 0;
    for s in spawns.drain(..) {
        if s.is_null() {
            continue;
        }
        if matches!(s["tag"].as_str(), Some("bounty" | "duck")) {
            normal.push(s);
            continue;
        }
        let a = action(&s, pos);
        pos += 1;
        let n = count(&s);
        let previous = seen.entry(a).or_insert(0);
        let first = *previous;
        *previous += n;
        if !picks
            .iter()
            .any(|&(id, j)| id == a && (first..first + n).contains(&j))
        {
            normal.push(s);
            continue;
        }
        for j in 0..n {
            let mut spawn = s.clone();
            spawn["count"] = json!(1);
            spawn["interval"] = json!(0);
            spawn["time"] = json!(spawn_time(&s, j));
            if picks.contains(&(a, first + j)) {
                spawn["enemyKey"] = json!(key);
                spawn["tag"] = json!("duck");
                // Each duck is worth 1 coin.
                spawn["bounty"] = json!({"coins":1,"ownerPlayerId":owner});
                if let Some(mods) = spawn["mods"].as_object_mut() {
                    mods.shift_remove("slot");
                }
                ducks.push(spawn);
            } else {
                normal.push(spawn);
            }
        }
    }
    normal.append(&mut ducks);
    *spawns = normal;
}

// Only the duck effect reads the original unmodified wave in a built-in
// battle-start event. Keep its eligibility check and its application together.
pub(crate) fn duck_for_round(m: &Match, seat: usize) -> Option<Map<String, Value>> {
    let ps = &m.players[seat];
    std::iter::once(ps)
        .chain(m.alive_players().filter(|p| p.player_id != ps.player_id))
        .find_map(|p| duck_params(m, p))
        .filter(|p| m.state.round >= p.get("round").and_then(int).unwrap_or(1))
}

impl Match {
    /// Some enemies of this round may be ducks, which pay for the kill without a bounty.
    pub fn meets_ducks(&self, seat: usize) -> bool {
        duck_for_round(self, seat).is_some()
    }
}

pub(crate) fn duck_global(m: &Match, seat: usize, ev: &mut Value) {
    if !matches!(ev["kind"].as_str(), Some("normal" | "boss" | "hidden")) {
        return;
    }
    let Some(params) = duck_for_round(m, seat) else {
        return;
    };
    let ps = &m.players[seat];
    if let Some((picks, key)) = duck_picks(m, seat, ev, &params)
        && let Some(spawns) = ev["spawns"].as_array_mut()
    {
        apply_duck_picks(spawns, &picks, &key, &ps.player_id);
    }
}
