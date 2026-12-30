use super::*;
use simcore_match::flow::phases::{Boundary, Flow};
use std::collections::BTreeMap;
fn h(seed: u32, i: u64) -> u64 {
    let mut x = (seed as u64) << 32 ^ i ^ 0x9E37_79B9_7F4A_7C15;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51afd7ed558ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
    x ^ (x >> 33)
}

fn numbered(v: &Value, name: fn(i64) -> i64) -> Value {
    let shift = |n: &Value| n.as_i64().map_or(n.clone(), |n| json!(name(n)));
    match v {
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| {
                let piece = matches!(k.as_str(), "uid" | "owner") && v.is_number();
                (k.clone(), if piece { shift(v) } else { numbered(v, name) })
            })
            .collect(),
        Value::Array(a) => {
            let names = match a.first().and_then(Value::as_str) {
                Some("deploy" | "sell" | "destroy") => 1..2,
                Some("equip") => 1..4,
                _ => 0..0,
            };
            let part = |(i, v)| if names.contains(&i) { shift(v) } else { numbered(v, name) };
            a.iter().enumerate().map(part).collect()
        }
        _ => v.clone(),
    }
}
fn in_view(uid: i64) -> i64 {
    uid * 7 + 100_000
}
fn in_simulation(uid: i64) -> i64 {
    (uid - 100_000) / 7
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn all_strategies() {
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|n| scope.spawn(move || run(1 + n * 450 / 4, 1 + (n + 1) * 450 / 4)))
            .collect();
        let mut total = BTreeMap::new();
        for handle in handles {
            for (k, v) in handle.join().unwrap() {
                *total.entry(k).or_insert(0u64) += v;
            }
        }
        assert_eq!(total["games.ok"], 900);
        assert_eq!(total.keys().filter(|k| k.starts_with("band.")).count(), 60);
        assert_eq!(total["receipts"], total["decisions"]);
        assert!(total["pudd.used"] > 0 && total["band.band_treasure"] > 0);

    });
}

fn run(lo: u32, hi: u32) -> BTreeMap<String, u64> {
    let season = season();
    let mode = "mode_single_20";
    let mut stats: BTreeMap<String, u64> = BTreeMap::new();
    let mut bump = |k: String| *stats.entry(k).or_default() += 1;
    let mut failures = 0;
    for seed in lo..hi {
        for policy in ["steady", "random"] {
            let game = Match::new(
                season.modes.get(mode).unwrap(),
                MatchOptions { seed },
                vec![Seat::from_account(0, &json!({})).unwrap()],
            )
            .unwrap();
            let mut flow = Flow::new(game).unwrap();
            let mut live = Live::default();
            let mut i = 0u64;
            let mut pending: Option<(i32, Value)> = None;
            let mut pending_checks = Value::Null;
            let mut projection = Value::Null;
            let mut prior_choice = Value::Null;
            let mut max_round = 0;
            let mut band = Value::Null;
            let outcome: Result<(), String> = (|| loop {
                let d = match flow.advance()? {
                    Boundary::Decision(d) => d,
                    Boundary::Result(_) => return Ok(()),
                    Boundary::Battle(_) => {
                        let round = flow.game.state.round;
                        let marks = flow.game.players[0].command_marks.clone();
                        let fields = flow.fight(&season.pack)?;
                        let mut result = fields[0].ordered_seats().next().unwrap().1.clone();
                        let own = live.book.as_ref().map(|b| b.player.command_marks.clone());
                        for chest in result["commandChests"].as_array_mut().into_iter().flatten() {
                            let i = marks.iter().position(|m| m["id"] == chest["id"]).unwrap();
                            chest["id"] = own.as_ref().unwrap()[i]["id"].clone();
                        }
                        pending = Some((round, result));
                        continue;
                    }
                };
                if let Some((round, result)) = pending.take() {
                    let boss = round == flow.game.gd.boss_round()
                        || Some(round) == flow.game.gd.hidden_round();
                    let mut req = json!({"op":"live_battle","game_id":"p","seat":0,"round":round,"result":result});
                    if boss {
                        req["victory"] =
                            json!(flow.game.state.boss_pool["hp"].as_f64().unwrap_or(1.) <= 0.);
                        bump("bossBattles".into());
                    }
                    live.request(season, &req)
                        .map_err(|e| format!("battle r{round}: {e}"))?;
                    bump("battles".into());
                }
                let source = numbered(&decision::view(&flow.game, 0, d.kind)?, in_view);
                let truth = &source["observation"];
                max_round = max_round.max(flow.game.state.round);
                let mut screen = truth.clone();
                for key in [
                    "activeBounties",
                    "activeTactics",
                    "lastBattle",
                    "commandMarks",
                ] {
                    screen.as_object_mut().unwrap().remove(key);
                }
                if d.kind != DecisionKind::Prep {
                    screen["self"] = if d.kind == DecisionKind::Card {
                        json!({"funds":truth["self"]["funds"]})
                    } else {
                        Value::Null
                    }
                } else {
                    // A leader's rest shows the common life alone.
                    if let Some(life) = screen.as_object_mut().unwrap().remove("teamLp").filter(Value::is_number) {
                        screen["self"]["lp"] = life;
                    }
                    for area in ["hand", "board", "temp"] {
                        for p in screen["self"][area].as_array_mut().into_iter().flatten() {
                            p.as_object_mut().map(|p| p.remove("sellPrice"));
                        }
                    }
                    for slot in screen["self"]["shop"]["slots"]
                        .as_array_mut()
                        .into_iter()
                        .flatten()
                    {
                        if slot["sold"] == true {
                            *slot = Value::Null;
                        }
                    }
                    for key in [
                        "itemIncome",
                        "pendingFunds",
                        "roundGained",
                        "perfectStreak",
                        "command",
                        "diyBring",
                        "overflowWarning",
                    ] {
                        screen["self"].as_object_mut().unwrap().remove(key);
                    }
                }
                if d.kind == DecisionKind::Prep && truth["self"]["command"]["usable"].is_boolean() {
                    screen["self"]["command"] = json!({"lit":truth["self"]["command"]["usable"]});
                }
                check_projection(&pending_checks, &projection, truth, &prior_choice)?;
                let mut req = json!({"op":"live_view","game_id":"p","mode":mode,"seat":0,"seats":1,"view":screen});
                let previous = pending_checks.take();
                if !previous.is_null() {
                    req["confirm"] = previous.clone();
                }
                if previous.is_null() && d.kind == DecisionKind::Prep && !truth["choice"].is_null()
                {
                    let known = check_covered_choice(season, &mut live, &req, truth)?;
                    bump(format!(
                        "coveredBonds.{}.{known}",
                        truth["choice"]["kind"].as_str().unwrap()
                    ));
                }
                let mut got = live
                    .request(season, &req)
                    .map_err(|e| format!("view {:?} r{}: {e}", d.kind, flow.game.state.round))?;
                if got["status"] == "waiting"
                    && previous["action"][0] == "useCommand"
                    && truth["self"]["command"]["usesLeft"].is_number()
                {
                    req["view"]["self"]["command"]["usesLeft"] =
                        truth["self"]["command"]["usesLeft"].clone();
                    got = live.request(season, &req)?;
                    bump("extra.counter".into());
                }
                if got["decision_id"].is_null() {
                    return Err(format!("r{} {previous} => {got}", truth["round"]));
                }
                if !previous.is_null() {
                    if got["status"] != "confirmed" {
                        return Err(format!("unconfirmed {previous}"));
                    }
                    bump("receipts".into());
                }
                {
                    let snap = live.request(season, &json!({"op":"live_export","game_id":"p"}))?;
                    live = Live::default();
                    live.request(
                        season,
                        &json!({"op":"live_import","game_id":"p","snapshot":snap["snapshot"]}),
                    )?;
                    req.as_object_mut().unwrap().remove("confirm");
                    let resumed = live.request(season, &req)?;
                    if resumed["observation"] != got["observation"]
                        || resumed["legal"] != got["legal"]
                    {
                        return Err(format!(
                            "resume {previous} r{} {:?}",
                            truth["round"], d.kind
                        ));
                    }
                    got = resumed;
                    bump("resumes".into());
                }
                let obs = &got["observation"];
                for key in [
                    "activeBounties",
                    "activeTactics",
                    "lastBattle",
                    "commandMarks",
                ] {
                    if obs[key] != truth[key] {
                        return Err(format!(
                            "MISMATCH {key} r{}: live {} sim {}",
                            flow.game.state.round, obs[key], truth[key]
                        ));
                    }
                }
                let own = if truth["teamLp"].is_null() { &truth["self"]["lp"] } else { &Value::Null };
                if (&obs["teamLp"], &obs["self"]["lp"]) != (&truth["teamLp"], own) {
                    return Err(format!("MISMATCH life r{}: {} {}", truth["round"], obs["teamLp"], obs["self"]["lp"]));
                }
                for key in [
                    "funds",
                    "strategy",
                    "itemIncome",
                    "pendingFunds",
                    "roundGained",
                    "perfectStreak",
                    "command",
                    "diyBring",
                    "overflowWarning",
                ] {
                    if obs["self"][key] != truth["self"][key] {
                        return Err(format!(
                            "MISMATCH {key} r{}: live {} sim {} after {previous} offer={}",
                            truth["round"],
                            obs["self"][key],
                            truth["self"][key],
                            truth["self"]["shop"]["offer"]
                        ));
                    }
                }
                for area in ["hand", "board", "temp"] {
                    if d.kind == DecisionKind::Prep && obs["self"][area] != truth["self"][area] {
                        return Err(format!(
                            "{area} r{} after {previous}: {} {}",
                            truth["round"], obs["self"][area], truth["self"][area]
                        ));
                    }
                }
                if d.kind == DecisionKind::Prep && obs["self"]["bonds"] != truth["self"]["bonds"] {
                    return Err(format!("bonds r{} after {previous}", truth["round"]));
                }
                if d.kind == DecisionKind::Card {
                    let known = check_card_bonds(&got, truth)?;
                    bump(format!("cardBonds.{known}"));
                }
                if d.kind == DecisionKind::Prep {
                    let slots = &truth["self"]["shop"]["slots"];
                    for (idx, slot) in slots.as_array().into_iter().flatten().enumerate() {
                        let seen = &obs["self"]["shop"]["slots"][idx];
                        if slot["sold"] == true
                            && (seen["sold"] != true || seen["id"] != slot["id"])
                        {
                            return Err(format!("lost sold slot {idx}: {slot} => {seen}"));
                        }
                    }
                }
                if got["legal"] != source["legal"] {
                    return Err(format!(
                        "legal r{} after {previous} live {} sim {}",
                        truth["round"], got["legal"], source["legal"]
                    ));
                }
                let legal = source["legal"].as_array().unwrap();
                let me = &truth["self"];
                let deploy = || -> Option<Value> {
                    if me["canArrange"] != true || h(seed, i * 3 + 2).is_multiple_of(2) {
                        return None;
                    }
                    for row in me["moves"].as_array()? {
                        if !me["hand"]
                            .as_array()?
                            .iter()
                            .any(|p| p["uid"] == row["uid"])
                        {
                            continue;
                        }
                        for (cell, mask) in me["deployMap"]
                            .as_array()?
                            .iter()
                            .zip(row["mask"].as_array()?)
                        {
                            if mask.as_u64()? & 2 != 0
                                && !me["board"]
                                    .as_array()?
                                    .iter()
                                    .any(|p| p["row"] == cell["row"] && p["col"] == cell["col"])
                            {
                                return Some(json!([
                                    "deploy",
                                    row["uid"],
                                    cell["row"],
                                    cell["col"],
                                    "RIGHT"
                                ]));
                            }
                        }
                    }
                    None
                };
                let a = if d.kind == DecisionKind::Band {
                    let bands: Vec<_> = legal.iter().filter(|a| a[0] == "pickBand").collect();
                    let a = bands[(seed as usize / 2) % bands.len()].clone();
                    band = a[1].clone();
                    bump(format!("band.{}", band.as_str().unwrap()));
                    a
                } else if let Some(a) = deploy() {
                    a
                } else if policy == "steady" {
                    match d.kind {
                        DecisionKind::Prep => [
                            "pickCommand",
                            "pickPersonalChoice",
                            "pickReward",
                            "useCommand",
                            "equip",
                            "buy",
                            "end",
                        ]
                        .iter()
                        .find_map(|op| legal.iter().find(|a| a[0] == *op))
                        .unwrap_or(&legal[0])
                        .clone(),
                        _ => legal[0].clone(),
                    }
                } else {
                    let non_end: Vec<_> = legal.iter().filter(|a| a[0] != "end").collect();
                    if !non_end.is_empty() && !h(seed, i * 3).is_multiple_of(6) {
                        non_end[(h(seed, i * 3 + 1) % non_end.len() as u64) as usize].clone()
                    } else {
                        legal[(h(seed, i * 3 + 1) % legal.len() as u64) as usize].clone()
                    }
                };
                if band == "band_pudd" && a[0] == "useCommand" {
                    bump("pudd.used".into());
                }
                bump(format!("op.{}", a[0].as_str().unwrap_or("?")));
                let cmd = json!({"op":"live_project","game_id":"p","seat":0,"decision_id":got["decision_id"],"action":a});
                let projected = live
                    .request(season, &cmd)
                    .map_err(|e| format!("project {a}: {e}"))?;
                if a[0] != "end" {
                    let mut stale = req.clone();
                    stale["confirm"] = json!({"decision_id":got["decision_id"],"action":a});
                    let wait = live.request(season, &stale)?;
                    if wait["status"] != "waiting" {
                        return Err(format!("stale receipt {a} {}", wait["status"]));
                    }
                    bump("stale".into());
                }
                let raw = numbered(&a, in_simulation);
                let raw = if a[0] == "deploy" {
                    flow.game.plan_move(0, &raw).unwrap().action()
                } else {
                    raw
                };
                let round = flow.game.state.round;
                flow.step(d.id, &raw)?;
                bump(format!(
                    "checks.{}",
                    projected["checks"].as_array().unwrap().len()
                ));
                prior_choice = truth["choice"].clone();
                projection = projected;
                pending_checks = json!({"decision_id":got["decision_id"],"action":a});
                if a[0] == "end" {
                    assert_eq!(projection["checks"], json!(["/battle"]));
                    let req = json!({"op":"live_view","mode":mode,"seats":1,"game_id":"p","seat":0,"view":{"round":round,"battle":true},"confirm":pending_checks.take()});
                    let ready = live.request(season, &req)?;
                    if ready["status"] != "confirmed" {
                        return Err(format!("end {ready}"));
                    }
                    bump("receipts".into());
                    let snap = live.request(season, &json!({"op":"live_export","game_id":"p"}))?;
                    live = Live::default();
                    live.request(
                        season,
                        &json!({"op":"live_import","game_id":"p","snapshot":snap["snapshot"]}),
                    )?;
                }
                i += 1;
                bump("decisions".into());
                if i > 2000 {
                    return Err("decision cap".into());
                }
            })();
            bump(format!("maxRound.{max_round:02}"));
            match outcome {
                Ok(()) => bump("games.ok".into()),
                Err(e) => {
                    bump("games.stopped".into());
                    eprintln!("STOP seed {seed} {policy} band {band}: {e}");
                    failures += 1;
                }
            }
        }
    }
    assert_eq!(failures, 0);
    stats
}

pub(super) fn check_covered_choice(
    season: &Season,
    live: &mut Live,
    req: &Value,
    truth: &Value,
) -> Result<bool, String> {
    let snap = json!({"op":"live_export","game_id":req["game_id"]});
    let snap = live.request(season, &snap)?["snapshot"].clone();
    let mut copy = Live::default();
    let import = json!({"op":"live_import","game_id":req["game_id"],"snapshot":snap});
    copy.request(season, &import)?;
    let mut page = req.clone();
    page["view"]["self"] = Value::Null;
    check_card_bonds(&copy.request(season, &page)?, truth)
}

pub(super) fn check_card_bonds(got: &Value, truth: &Value) -> Result<bool, String> {
    let open = |path: &str| got["unknown"].as_array().unwrap().iter().any(|p| p == path);
    if open("/self/board") {
        return Ok(false);
    }
    let rows = |o: &Value| {
        let mut rows = o["self"]["bonds"].as_array().cloned().unwrap_or_default();
        for b in &mut rows {
            if open(&format!("/self/bonds/{}", b["bondId"].as_str().unwrap())) {
                b["layers"] = Value::Null;
            }
        }
        rows.retain(|b| b["count"] != 0 || !b["layers"].is_null());
        rows
    };
    let (seen, real) = (rows(&got["observation"]), rows(truth));
    if seen != real {
        return Err(format!("card bonds r{}: {seen:?} vs {real:?}", truth["round"]));
    }
    Ok(true)
}

pub(super) fn check_projection(
    pending_checks: &Value,
    projection: &Value,
    truth: &Value,
    prior_choice: &Value,
) -> Result<(), String> {
    if !pending_checks.is_null() {
        let action = &pending_checks["action"];
        let random = serde_json::from_value(projection["readback"].clone()).unwrap();
        for path in projection["checks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
        {
            let ok = match path {
                "/choice" => &truth["choice"] != prior_choice,
                "/source" => !projection::has_source(truth, action),
                _ if projection::overlaps(&random, path) => {
                    truth.pointer(path).is_some()
                        && projection["expected"]
                            .pointer(path)
                            .is_none_or(Value::is_null)
                }
                _ => {
                    projection::fact(&projection["expected"], path) == projection::fact(truth, path)
                }
            };
            if !ok {
                return Err(format!(
                    "check {path} after {action} expected {} got {}",
                    projection::fact(&projection["expected"], path),
                    projection::fact(truth, path)
                ));
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn chained_draw_reads_back_the_worn_hammer_in_round_nine() {
    run(176, 177);
}
