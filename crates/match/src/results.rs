use crate::{
    array,
    board::parse_key,
    bonds_meta::{activated_layers, bond_list},
    gamedata::GameData,
    int,
    match_state::Match,
    number,
    player_state::{PieceKind, PlayerState},
    truthy,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::cmp::Ordering;

pub fn assign_titles(gd: &GameData, players: &[&PlayerState], victory: bool) -> Map<String, Value> {
    struct Candidate<'a> {
        ps: &'a PlayerState,
        title: usize,
        rank: usize,
        relative: f64,
    }

    let titles = gd.titles();
    let mut candidates = Vec::new();
    for (title, t) in titles.iter().enumerate() {
        let Some(stat) = t["stat"].as_str() else {
            continue;
        };
        if truthy(&t["onlyOnWin"]) && !victory {
            continue;
        }
        let min = t["rule"] == "min";
        let values: Vec<_> = players
            .iter()
            .copied()
            .filter(|p| !min || p.alive)
            .filter_map(|ps| {
                let read = |key| ps.stats.get(key).map_or(0., number);
                let value = match stat {
                    "activatedLayers" => activated_layers(&ps.bonds),
                    "lpRemaining" if ps.alive => ps.lp_at_final.unwrap_or(ps.lp).max(0.),
                    "lpRemaining" => 0.,
                    "lpLost" => read("lpLost").max(0.),
                    "fundsSpent" => read("gold"),
                    "bossDamage" | "merges" | "itemsEquipped" => read(stat),
                    _ => return None,
                };
                let value = if min || value.is_nan() {
                    value.max(0.)
                } else {
                    value
                };
                Some((ps, value))
            })
            .collect();
        let mut sorted: Vec<_> = values.iter().map(|&(_, v)| v).collect();
        sorted.sort_by(|a, b| {
            let cmp = a.partial_cmp(b).unwrap_or(Ordering::Equal);
            if min { cmp } else { cmp.reverse() }
        });
        let Some(&best) = sorted.first() else {
            continue;
        };
        for (ps, value) in values {
            if !min && value <= 0. {
                continue;
            }
            // Counting strictly better entries gives the same rank to tied values.
            let rank = sorted.partition_point(|&v| if min { v < value } else { v > value });
            let relative = if min {
                (best + 1.) / (value + 1.)
            } else {
                value / best
            };
            candidates.push(Candidate {
                ps,
                title,
                rank,
                relative,
            });
        }
    }
    candidates.sort_by(|a, b| {
        a.rank
            .cmp(&b.rank)
            .then_with(|| {
                b.relative
                    .partial_cmp(&a.relative)
                    .unwrap_or(Ordering::Equal)
            })
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.ps.seat.cmp(&b.ps.seat))
    });
    let mut out = Map::new();
    let mut used = Vec::new();
    for c in candidates {
        let title = &titles[c.title];
        let id = title.get("id");
        if out.contains_key(&c.ps.player_id) || used.contains(&id) {
            continue;
        }
        let row = ["id", "name", "picId", "text"]
            .into_iter()
            .filter_map(|k| title.get(k).map(|v| (k.into(), v.clone())))
            .collect();
        out.insert(c.ps.player_id.clone(), Value::Object(row));
        used.push(id);
    }
    out
}

fn trophies_for(gd: &GameData, rounds_passed: i32, hidden_cleared: bool) -> f64 {
    let tr = &gd.config()["trophies"];
    if !truthy(tr) || gd.is_solo() {
        return 0.;
    }
    let diff = gd.difficulty();
    if hidden_cleared && let Some(n) = tr["hiddenCore"][diff.as_ref()].as_f64() {
        return n;
    }
    array(&tr["byRoundsPassed"])
        .iter()
        .find(|row| {
            row.get("maxRound")
                .is_some_and(|n| f64::from(rounds_passed) <= number(n))
        })
        .map_or(0., |row| {
            let n = number(&row[diff.as_ref()]);
            if n.is_nan() { 0. } else { n }
        })
}

fn reward_for(gd: &GameData, rounds_passed: i32) -> f64 {
    let rw = &gd.config()["rewards"];
    let Some(row) = array(&rw["baseByRoundsPassed"]).iter().rfind(|r| {
        r.get("round")
            .is_some_and(|n| number(n) <= f64::from(rounds_passed))
    }) else {
        return 0.;
    };
    let factor = |v: &Value| if truthy(v) { number(v) } else { 1. };
    let df = factor(&rw["difficultyFactor"][gd.difficulty().as_ref()]);
    let mf = factor(&rw["modeFactor"][if gd.is_solo() { "SINGLE" } else { "MULTI" }]);
    js_round(row.get("count").map_or(f64::NAN, number) * df * mf)
}

fn js_round(n: f64) -> f64 {
    let floor = n.floor();
    if n - floor >= 0.5 { floor + 1. } else { floor }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub victory: bool,
    pub hidden_reached: bool,
    pub hidden_cleared: bool,
    pub reason: String,
}

pub fn build_result(m: &Match, outcome: &Outcome) -> Value {
    let gd = &m.gd;
    let mut players: Vec<_> = m.players.iter().collect();
    players.sort_by_key(|ps| ps.seat);
    let contenders: Vec<_> = players
        .iter()
        .copied()
        .filter(|ps| ps.deferred.get("aiTakeoverRound").and_then(int).is_none())
        .collect();
    let titles = assign_titles(gd, &contenders, outcome.victory);
    let team_rounds = if outcome.victory {
        gd.boss_round() + i32::from(outcome.hidden_cleared)
    } else {
        m.state.round.min(gd.boss_round()).saturating_sub(1).max(0)
    };
    let test = m.state.deferred.get("test") == Some(&Value::Bool(true));
    let rows: Vec<_> = players.into_iter().map(|ps| {
        let rounds_passed = match ps.eliminated_round {
            Some(round) if !ps.alive => round.saturating_sub(1).max(0),
            _ => team_rounds,
        };
        let lineup: Vec<_> = ps.board_order().into_iter().filter_map(|(key, piece)| {
            if piece.kind != PieceKind::Chess { return None; }
            let (r,c) = parse_key(key)?;
            let mut entry = json!({"id":piece.id,"golden":gd.is_golden(&piece.id),
                "tier":gd.tier_of(&piece.id),"row":r,"col":c,
                "items":piece.items.iter().flatten().map(|i| &i.id).collect::<Vec<_>>()});
            if let Some(pick) = ps.diy_pick_of(&piece.id) {
                entry["diy"] = json!(pick);
            }
            if let Some(rec) = gd.chess(&piece.id)
                && ps.fields_stand_in(gd, rec)
                && let Some(si) = gd.stand_in(&piece.id)
                && truthy(&si["standInFor"])
            {
                entry["standInFor"] = si["standInFor"].clone();
            }
            Some(entry)
        }).collect();
        let cleared = outcome.victory && ps.alive;
        let bonds: Vec<_> = bond_list(gd, &ps.bonds).into_iter()
            .filter(|b| b["active"] == true || number(&b["layers"]) > 0.).collect();
        let mut stats: Map<_, _> = ["kills", "leaks", "gold", "refreshes", "merges", "itemsEquipped", "lpLost", "perfectRounds"]
            .into_iter().filter_map(|key| ps.stats.get(key).map(|v| (key.into(), v.clone()))).collect();
        for key in ["dmgDealt", "bossDamage"] {
            stats.insert(key.into(), json!(js_round(ps.stats.get(key).map_or(f64::NAN, number))));
        }
        stats.insert("activatedLayers".into(), json!(activated_layers(&ps.bonds)));

        let takeover = ps.deferred.get("aiTakeoverRound").and_then(int);
        let awards = !test && takeover.is_none();
        let mut row = json!({
            "playerId":ps.player_id,"seat":ps.seat,"left":ps.left,"alive":ps.alive,
            "victory":cleared,"roundsPassed":rounds_passed,"creditedKills":ps.credited_kills,
            "eliminatedRound":ps.eliminated_round,"lp":ps.lp.max(0.),"bandId":ps.band_id,"lineup":lineup,
            "bonds":bonds,"stats":stats,"title":if awards { titles.get(&ps.player_id) } else { None },
            "trophies":if awards { trophies_for(gd,rounds_passed,cleared && outcome.hidden_cleared) } else { 0. },
            "reward":if awards { reward_for(gd,rounds_passed) } else { 0. },
        });
        if let Some(name) = ps.deferred.get("name") {
            row["name"] = name.clone();
        }
        if let Some(round) = takeover {
            row["aiTakeoverRound"] = json!(round);
        }
        row
    }).collect();
    let mut out = json!({
        "t":"m.result","victory":outcome.victory,"roundsPassed":team_rounds,
        "hiddenReached":outcome.hidden_reached,"hiddenCleared":outcome.hidden_cleared,"reason":outcome.reason,
        "teamLp":m.state.team_lp.map(|lp| js_round(lp).max(0.)),
        "modeId":m.state.mode_id,"difficulty":m.state.difficulty,"stageId":m.state.stage_id,
        "bossId":m.state.boss_id,"hiddenBossId":m.state.hidden_boss_id,"seed":m.state.seed,
        "durationMs":m.state.deferred.get("startedAt").and_then(Value::as_f64).map(|at| (m.clock.now() - at).max(0.)),
        "players":rows,
    });
    if let Some(version) = m.state.version.as_deref().filter(|v| !v.is_empty()) {
        out["version"] = json!(version);
    }
    if test {
        out["test"] = json!(true);
        let n = m.state.deferred.get("testActions").map_or(0., number);
        out["testActions"] = json!(n.trunc().rem_euclid(4_294_967_296.) as u32 as i32);
        if m.state.deferred.get("testReplayable") == Some(&Value::Bool(false)) {
            out["testReplayable"] = json!(false);
        }
    }
    out
}
