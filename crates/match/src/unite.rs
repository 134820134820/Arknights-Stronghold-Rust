use crate::{
    array,
    bonds_meta::layer_gain_room,
    match_state::Match,
    num, number,
    player_state::{PieceKind, PlayerState},
    truthy,
    waves::build_unite_wave,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

// Columns between the left and right player's halves.
const RIGHT_OFFSET: i32 = 8;

#[derive(Debug, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitePlan {
    pub helpers: Vec<String>,
    pub leakers: Vec<String>,
    pub leaked: Vec<Value>,
    pub not_reentered: BTreeMap<String, usize>,
}

fn result_for<'a>(results: &'a [(String, Value)], id: &str) -> Option<&'a Value> {
    results.iter().find(|(pid, _)| pid == id).map(|(_, r)| r)
}

pub fn plan_unite(m: &Match, results: &[(String, Value)]) -> Option<UnitePlan> {
    if m.state.is_solo {
        return None;
    }
    let mut leakers = Vec::new();
    let mut perfects = Vec::new();
    for ps in m.alive_players() {
        let Some(r) = result_for(results, &ps.player_id).filter(|r| truthy(r)) else {
            continue;
        };
        let leaks = array(&r["leaked"]);
        if leaks.iter().any(|l| truthy(l) && l["counted"] != false) {
            leakers.push((ps, leaks));
        } else if r["perfect"] != false {
            perfects.push(ps);
        }
    }
    if leakers.is_empty() || perfects.is_empty() {
        return None;
    }
    let helpers = helper_order(m, &perfects, results);
    let mut leaked = Vec::new();
    let mut not_reentered = BTreeMap::new();
    for (ps, leaks) in &leakers {
        for l in leaks.iter().filter(|l| truthy(l) && l["counted"] != false) {
            let key = l["enemyKey"].as_str().unwrap_or_default();
            if m.gd.enemy(key).is_none() {
                *not_reentered.entry(ps.player_id.clone()).or_default() += 1;
                continue;
            }
            let mods = &l["mods"];
            let id = &mods["bountyId"];
            let mut bounty = Value::Null;
            if truthy(id) {
                if let Some(b) = ps.bounties.iter().find(|b| b["id"] == *id) {
                    let card = &b["card"];
                    let coin = number(&card["coin"]);
                    if card["payout"] != "perfect" && coin > 0. && card["enemyKey"] == key {
                        bounty = json!({"coins":coin.trunc(),"ownerPlayerId":ps.player_id});
                    }
                }
            } else {
                let extra = number(&mods["bountyCoins"]).trunc();
                if extra > 0. {
                    bounty = json!({"coins":extra,"ownerPlayerId":ps.player_id});
                }
            }
            leaked.push(json!({
                "enemyKey":key,"mods":if truthy(mods) { mods } else { &Value::Null },
                "lpr":l.get("lpr").filter(|v| !v.is_null()).unwrap_or(&json!(1)),
                "sourcePlayerId":ps.player_id,"tag":l["tag"],"isToken":l["isToken"],"bounty":bounty,
            }));
        }
    }
    Some(UnitePlan {
        helpers: helpers.iter().map(|p| p.player_id.clone()).collect(),
        leakers: leakers.iter().map(|(p, _)| p.player_id.clone()).collect(),
        leaked,
        not_reentered,
    })
}

#[derive(Debug, Serialize)]
pub struct HelperStats {
    pub units: i32,
    pub active: bool,
    pub layers: f64,
    pub standing: usize,
}

pub fn helper_stats(ps: &PlayerState, results: &[(String, Value)]) -> HelperStats {
    let units = ps.deploy_count();
    let mut active = false;
    let mut layers = 0.;
    for (id, bond) in ps.bonds.iter().filter(|(_, b)| b.active) {
        active = true;
        let stored = ps
            .layers
            .get(id)
            .copied()
            .filter(|n| *n != 0.)
            .unwrap_or(bond.layers);
        let gain = ps
            .pending_layer_gains
            .as_ref()
            .and_then(|gains| gains.get(id))
            .copied()
            .filter(|n| n.is_finite())
            .unwrap_or_default();
        layers += stored + layer_gain_room(stored, gain.floor());
    }
    let end = result_for(results, &ps.player_id).map_or(&[][..], |r| array(&r["unitsEnd"]));
    let standing = if end.is_empty() {
        units as usize
    } else {
        let op_uids: BTreeSet<_> = ps
            .board
            .iter()
            .filter(|(_, p)| p.kind == PieceKind::Chess)
            .map(|(_, p)| p.uid)
            .collect();
        end.iter()
            .filter(|u| {
                uid(&u["uid"]).is_some_and(|id| op_uids.contains(&id)) && truthy(&u["alive"])
            })
            .count()
    };
    HelperStats {
        units,
        active,
        layers,
        standing,
    }
}

fn uid(value: &Value) -> Option<u64> {
    if let Some(uid) = value.as_u64() {
        return Some(uid);
    }
    let uid = value.as_f64()?;
    (uid >= 0. && uid.fract() == 0. && uid < u64::MAX as f64).then_some(uid as u64)
}

pub fn helper_order<'a>(
    m: &Match,
    perfects: &[&'a PlayerState],
    results: &[(String, Value)],
) -> Vec<&'a PlayerState> {
    let max_helpers = crate::int(&m.gd.unite()["maxHelpers"]).unwrap_or_default() as usize;
    let mut ranked: Vec<_> = perfects
        .iter()
        .map(|&ps| (ps, helper_stats(ps, results)))
        .collect();
    ranked.sort_by_key(|(p, s)| {
        (
            Reverse(s.units),
            Reverse(s.active),
            Reverse(s.standing),
            p.seat,
        )
    });
    ranked.truncate(max_helpers);
    ranked.sort_by(|(a, sa), (b, sb)| {
        (sb.units, sb.active)
            .cmp(&(sa.units, sa.active))
            .then_with(|| sb.layers.total_cmp(&sa.layers))
            .then_with(|| sb.standing.cmp(&sa.standing))
            .then_with(|| a.seat.cmp(&b.seat))
    });
    ranked.into_iter().map(|(ps, _)| ps).collect()
}

pub struct UniteBattleInput<'a> {
    pub side: &'static str,
    pub col_offset: i32,
    pub carry: &'a BTreeMap<u64, Value>,
    pub reached: bool,
}

pub struct UniteBattleStart<'a> {
    pub input: &'a mut Value,
    pub kind: &'static str,
    pub round: i32,
    pub spawns: &'a mut Vec<Value>,
}

/// For each helper in order, `battle_input` builds the input, then `dispatch` runs the battle-start
/// effects. `dispatch` may edit the input in place and return a replacement for it.
pub fn unite_battle_opts(
    m: &mut Match,
    plan: &UnitePlan,
    time_limit: f64,
    mut battle_input: impl FnMut(&mut Match, &str, UniteBattleInput<'_>) -> Value,
    mut dispatch: impl FnMut(&mut Match, &str, UniteBattleStart<'_>) -> Option<Value>,
) -> (Value, Vec<Value>) {
    let mut wave = build_unite_wave(&m.gd, &plan.leaked, plan.helpers.len() as i32, time_limit);
    let mut players = Vec::new();
    for (i, id) in plan.helpers.iter().enumerate() {
        let Some(ps) = m.players.iter().find(|p| p.player_id == *id) else {
            continue;
        };
        let r = result_for(&m.state.last_results, id).unwrap_or(&Value::Null);
        let summon_uids: BTreeSet<_> = ps
            .board
            .iter()
            .filter(|(_, p)| p.kind == PieceKind::Token)
            .map(|(_, p)| p.uid)
            .collect();
        let mut carry = BTreeMap::new();
        for u in array(&r["unitsEnd"]) {
            let Some(uid) = uid(&u["uid"]) else {
                continue;
            };
            let sp = num(&u["sp"], 0.).max(0.);
            let alive = truthy(&u["alive"]);
            let percent = |n: f64, least: f64| (n * 100.).round_ties_even().clamp(least, 100.) / 100.;
            let state = if summon_uids.contains(&uid) {
                if !alive {
                    continue;
                }
                json!({"sp":sp})
            } else if !alive {
                json!({"down":true,"respawnProgress":percent(num(&u["respawnProgress"], 0.), 0.)})
            } else {
                json!({"hpPct":percent(num(&u["hpPct"], 1.), 1.),"sp":sp})
            };
            carry.insert(uid, state);
        }
        let col_offset = if plan.helpers.len() > 1 && i == 0 {
            RIGHT_OFFSET
        } else {
            0
        };
        let mut input = battle_input(
            m,
            id,
            UniteBattleInput {
                side: "L",
                col_offset,
                carry: &carry,
                reached: true,
            },
        );
        let ev = UniteBattleStart {
            input: &mut input,
            kind: "unite",
            round: m.state.round,
            spawns: wave["spawns"]
                .as_array_mut()
                .expect("build_unite_wave spawns"),
        };
        let replacement = dispatch(m, id, ev);
        players.push(
            replacement
                .filter(|v| v.is_object() || v.is_array())
                .unwrap_or(input),
        );
    }
    (wave, players)
}

pub(crate) fn survivor_counts<'a>(
    plan: &UnitePlan,
    seats: impl Iterator<Item = &'a Value>,
    unspawned: &[Value],
) -> BTreeMap<String, usize> {
    let mut out = plan.not_reentered.clone();
    for pp in seats {
        for l in array(&pp["leaked"]) {
            if let Some(id) = l["sourcePlayerId"].as_str().filter(|id| !id.is_empty())
                && l["counted"] != false
                && !truthy(&l["uniteRuntime"])
            {
                *out.entry(id.into()).or_default() += 1;
            }
        }
    }
    for u in unspawned {
        if let Some(id) = u["sourcePlayerId"].as_str().filter(|id| !id.is_empty()) {
            *out.entry(id.into()).or_default() += 1;
        }
    }
    out
}
