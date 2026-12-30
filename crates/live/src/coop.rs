//! One live seat in a four-player match. The ordinary and rescue fields share a receipt.
use super::*;
use simcore_match::{
    flow::phases::{Boundary, Flow},
    match_state::Phase,
};
use std::collections::BTreeMap;
type Counts = BTreeMap<String, usize>;
fn bump(c: &mut Counts, k: impl Into<String>) {
    *c.entry(k.into()).or_default() += 1
}
fn pick(source: &Value, kind: DecisionKind, seed: u32, idle: bool) -> Value {
    let legal = source["legal"].as_array().unwrap();
    let find = |op: &str| legal.iter().find(|a| a[0] == op);
    if kind == DecisionKind::Band {
        if seed.is_multiple_of(3)
            && let Some(a) = find("skipBand")
        {
            return a.clone();
        }
        let bands: Vec<_> = legal.iter().filter(|a| a[0] == "pickBand").collect();
        return bands[(seed as usize * 7) % bands.len()].clone();
    }
    if kind != DecisionKind::Prep {
        return legal[0].clone();
    }
    for op in ["pickPersonalChoice", "pickCommand", "pickReward"] {
        if let Some(a) = find(op) {
            return a.clone();
        }
    }
    let me = &source["observation"]["self"];
    if !idle {
        if me["canArrange"] == true {
            for row in me["moves"].as_array().unwrap() {
                if !me["hand"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["uid"] == row["uid"])
                {
                    continue;
                }
                let cells = me["deployMap"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .zip(row["mask"].as_array().unwrap());
                if let Some((cell, _)) = cells
                    .filter(|(c, m)| {
                        m.as_u64().unwrap() & 2 != 0
                            && !me["board"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|p| p["row"] == c["row"] && p["col"] == c["col"])
                    })
                    .min_by_key(|(c, _)| {
                        (c["col"].as_i64().unwrap() - 4).abs() * 2
                            + (c["row"].as_i64().unwrap() - 10).abs()
                    })
                {
                    return json!(["deploy", row["uid"], cell["row"], cell["col"], "RIGHT"]);
                }
            }
        }
        if let Some(a) = find("equip") {
            return a.clone();
        }
        if let Some(a) = legal
            .iter()
            .filter(|a| a[0] == "buy")
            .find(|a| me["shop"]["slots"][a[1].as_u64().unwrap() as usize]["kind"] == "chess")
        {
            return a.clone();
        }
        for op in ["levelUp", "buy"] {
            if let Some(a) = find(op) {
                return a.clone();
            }
        }
    }
    find("end").unwrap_or(&legal[0]).clone()
}
fn screen(o: &Value, kind: DecisionKind, team_life: f64) -> Value {
    let mut v = json!({"round":o["round"],"map":o["map"],"choice":o["choice"]});
    // Each boss field names its leader. The hidden round has another one.
    if o["self"]["deployField"]
        .as_str()
        .is_some_and(|f| f != "normal")
    {
        v["boss"] = o["boss"].clone();
    }
    if o["round"] == 0 {
        for k in ["boss", "factions", "disabledBonds"] {
            v[k] = o[k].clone()
        }
    }
    if kind == DecisionKind::Card {
        for card in v["choice"]["cards"].as_array_mut().unwrap() {
            card.as_object_mut().unwrap().remove("team");
        }
        v["self"] = json!({"lp":o["self"]["lp"],"funds":o["self"]["funds"]});
    }
    if kind != DecisionKind::Prep {
        return v;
    }
    let me = &o["self"];
    let mut page = json!({});
    for k in [
        "strategy",
        "lp",
        "funds",
        "board",
        "temp",
        "hand",
        "deployField",
        "deployCap",
        "shop",
    ] {
        page[k] = me[k].clone()
    }
    // A leader's rest shows the life of the whole team.
    if me["deployField"] != "normal" {
        page["lp"] = json!(team_life);
    }
    for slot in page["shop"]["slots"].as_array_mut().into_iter().flatten() {
        if slot["sold"] == true {
            *slot = Value::Null
        }
    }
    page["bonds"] = me["bonds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["active"] == true)
        .map(|b| json!({"bondId":b["bondId"],"layers":b["layers"]}))
        .collect();
    if me["command"]["usable"].is_boolean() {
        page["command"] = json!({"lit":me["command"]["usable"]})
    }
    v["self"] = page;
    // The panel shows enemy types only. Training bounties are listed apart.
    let mut kinds: Vec<_> = o["nextEnemies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["source"] != "bounty")
        .filter_map(|e| e["enemyKey"].as_str())
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    v["enemyKinds"] = json!(kinds);
    v
}

fn check_preview(got: &Value, o: &Value, c: &mut Counts) -> Result<(), String> {
    let obs = &got["observation"];
    let field = o["self"]["deployField"].as_str().unwrap();
    if obs["previewSource"] != "uniqueKinds" {
        assert!(obs["nextEnemies"].is_null());
        bump(c, format!("preview.unresolved.{field}"));
        return Ok(());
    }
    let truth: Vec<_> = o["nextEnemies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["source"] != "bounty")
        .collect();
    let rows: Vec<_> = obs["nextEnemies"].as_array().unwrap().iter().collect();
    let spaced = o["activeBounties"].as_array().is_some_and(|b| !b.is_empty());
    let units = |rows: &[&Value]| {
        let mut sums = std::collections::BTreeMap::new();
        for r in rows {
            *sums.entry(format!("{} {}", r["enemyKey"], r["gate"])).or_insert(0.) += r["count"].as_f64().unwrap();
        }
        sums
    };
    if if spaced { units(&rows) != units(&truth) } else { rows != truth } {
        return Err(format!(
            "r{} {field} preview {} vs {}",
            o["round"], obs["nextEnemies"], o["nextEnemies"]
        ));
    }
    bump(c, format!("preview.unique.{field}"));
    Ok(())
}
// Only the active rings were read. An unknown balance may account
// for a zero-count row being absent, never for a different active row.
fn check_bonds(got: &Value, o: &Value, c: &mut Counts) -> Result<(), String> {
    let mut truth = o["self"]["bonds"].as_array().unwrap().clone();
    let live = got["observation"]["self"]["bonds"].as_array().unwrap();
    let mut missing = false;
    for path in got["unknown"].as_array().unwrap() {
        let Some(id) = path.as_str().unwrap().strip_prefix("/self/bonds/") else {
            continue;
        };
        if let Some(b) = truth.iter_mut().find(|b| b["bondId"] == id) {
            assert_ne!(b["active"], true);
            missing = true;
            b["layers"] = Value::Null;
        }
        truth.retain(|b| {
            b["bondId"] != id || b["count"] != 0 || live.iter().any(|y| y["bondId"] == id)
        });
    }
    if missing {
        bump(c, "uncertainLayer");
    }
    if live != &truth {
        return Err(format!(
            "bond mismatch in r{}: {:?} vs {:?}",
            o["round"],
            live.iter()
                .filter(|b| !truth.contains(b))
                .collect::<Vec<_>>(),
            truth
                .iter()
                .filter(|b| !live.contains(b))
                .collect::<Vec<_>>()
        ));
    }
    Ok(())
}

fn check_frame(
    got: &Value,
    source: &Value,
    kind: DecisionKind,
    exchange: bool,
    team_life: f64,
    c: &mut Counts,
) -> Result<(), String> {
    let o = &source["observation"];
    let obs = &got["observation"];
    let mut command = o["self"]["command"].clone();
    let mut legal = source["legal"].clone();
    if exchange {
        // A lower living ally cannot be inferred from a lit button.
        command["usable"] = Value::Null;
        command["targets"] = json!([]);
        legal
            .as_array_mut()
            .unwrap()
            .retain(|a| a[0] != "useCommand");
    }
    if kind == DecisionKind::Prep && obs["self"]["command"] != command {
        return Err("command mismatch".into());
    }
    if got["legal"] != legal {
        return Err(format!("legal {} vs {legal}", got["legal"]));
    }
    for p in [
        "/lastBattle",
        "/activeTactics",
        "/activeBounties",
        "/commandMarks",
        "/self/strategy",
        "/self/funds",
        "/self/lp",
        "/self/pendingFunds",
        "/self/itemIncome",
        "/self/roundGained",
        "/self/perfectStreak",
        "/self/overflowWarning",
        "/self/diyBring",
        "/self/bonds",
        "/self/deployMap",
        "/self/moves",
    ] {
        if kind != DecisionKind::Prep && p.starts_with("/self/") {
            continue;
        }
        if got["unknown"].as_array().unwrap().iter().any(|x| x == p) {
            if !matches!(
                p,
                "/activeTactics" | "/self/overflowWarning" | "/self/roundGained"
            ) || !obs.pointer(p).is_some_and(Value::is_null)
            {
                return Err(format!("unexpected unknown {p}"));
            }
            bump(c, format!("unknown{p}"));
            continue;
        }
        if p == "/self/bonds" {
            check_bonds(got, o, c)?;
            continue;
        }
        if p == "/self/lp" && o["self"]["deployField"] != "normal" {
            assert!(obs["self"]["lp"].is_null());
            assert_eq!(obs["teamLp"], team_life);
            assert_eq!(o["teamLp"], team_life);
            bump(c, "teamLife");
            continue;
        }
        if obs.pointer(p) != o.pointer(p) {
            return Err(format!(
                "{:?} {p}: {} vs {}",
                kind,
                obs.pointer(p).unwrap_or(&Value::Null),
                o.pointer(p).unwrap_or(&Value::Null)
            ));
        }
    }

    Ok(())
}

fn run(season: &Season, mode: &str, seed: u32, seat: usize, c: &mut Counts) -> Result<(), String> {
    let gd = season.modes.get(mode)?;
    let game = Match::new(
        gd,
        MatchOptions { seed },
        (0..4)
            .map(|i| Seat::from_account(i, &json!({})).unwrap())
            .collect(),
    )?;
    let mut flow = Flow::new(game)?;
    let mut live = Live::default();
    let mut pending = Value::Null;
    let mut projection = Value::Null;
    let mut previous_choice = Value::Null;
    let mut turned = 0;
    let mut old_side = None;
    let mut dead = false;
    let mut last = 0;
    let mut log = String::new();
    for _ in 0..4000 {
        let turn = match flow.advance()? {
            Boundary::Decision(d) => d,
            Boundary::Result(_) => {
                assert!(pending.is_null());
                assert!(live.current.is_none());
                bump(c, format!("round.{}", flow.game.state.round));
                bump(c, "games");
                return Ok(());
            }
            Boundary::Battle(_) => {
                let phase = flow.game.state.phase;
                let round = flow.game.state.round;
                let alive = flow.game.players[seat].alive;
                let pid = flow.game.players[seat].player_id.clone();
                flow.fight(&season.pack)?;
                if phase == Phase::Unite {
                    bump(c, "unite");
                    continue;
                }
                if !alive {
                    assert!(live.current.is_none());
                    bump(c, "spectating");
                    continue;
                }
                let battle = &flow
                    .game
                    .state
                    .last_results
                    .iter()
                    .find(|(id, _)| *id == pid)
                    .unwrap()
                    .1;
                let leaks = simcore_match::fields::count_leaks(battle);
                let mut req = json!({"op":"live_battle","game_id":"team","seat":seat,"round":round,"result":{"leaks":leaks}});
                if phase != Phase::Combat {
                    req["victory"] = json!(flow.game.state.boss_pool["hp"].as_f64().unwrap() <= 0.)
                }
                let result = live
                    .request(season, &req)
                    .map_err(|e| format!("battle {req} {e}"))?;
                assert!(
                    result["unknown"]
                        .as_array()
                        .unwrap()
                        .contains(&json!(if phase == Phase::Combat { "/self/lp" } else { "/teamLp" }))
                );
                bump(c, "lpReadback");
                bump(c, "battles");
                continue;
            }
        };
        let own = turn.seat == seat;
        let round = flow.game.state.round;
        if !flow.game.players[seat].alive && !dead {
            bump(c, "eliminated");
            dead = true;
        }
        let source = decision::view(&flow.game, turn.seat, turn.kind)?;
        let mut a = pick(
            &source,
            turn.kind,
            seed,
            seed.is_multiple_of(2) && turn.seat == 0,
        );
        if own {
            assert!(!dead);
            if round != last {
                last = round;
                log.clear()
            }
            let o = &source["observation"];
            let mut req = json!({"op":"live_view","game_id":"team","seats":4,"seat":seat,"mode":mode,"view":screen(o,turn.kind,flow.game.team_life())});
            if !pending.is_null() {
                super::paired::check_projection(&pending, &projection, o, &previous_choice)?;
                bump(c, "checked");
                req["confirm"] = pending.take()
            }
            if req["confirm"].is_null()
                && turn.kind == DecisionKind::Prep
                && !o["choice"].is_null()
            {
                let known = super::paired::check_covered_choice(season, &mut live, &req, o)?;
                bump(c, format!("coveredBonds.{}.{known}", o["choice"]["kind"].as_str().unwrap()));
            }
            let mut got = live
                .request(season, &req)
                .map_err(|e| format!("r{round} {log} {:?} {e}", turn.kind))?;
            if got["decision_id"].is_null() {
                return Err(format!("r{round} {log} {:?} {got}", turn.kind));
            }
            if !req["confirm"].is_null() {
                assert_eq!(got["status"], "confirmed");
                bump(c, "receipts")
            }
            let snapshot =
                live.request(season, &json!({"op":"live_export","game_id":"team"}))?["snapshot"]
                    .clone();
            let resume = || -> Result<Live, String> {
                let mut restored = Live::default();
                restored.request(
                    season,
                    &json!({"op":"live_import","game_id":"team","snapshot":snapshot}),
                )?;
                Ok(restored)
            };
            live = resume()?;
            req.as_object_mut().unwrap().remove("confirm");
            let resumed = live.request(season, &req)?;
            if resumed["legal"] != got["legal"] || resumed["observation"] != got["observation"] {
                return Err(format!("resume r{round} {log} {}", resumed["status"]));
            }
            got = resumed;
            bump(c, "resumes");
            let picked = o["choice"]["idx"].as_u64().unwrap_or_default() as usize;
            if picked > 0 && (seed as i32 + round) % 2 == 0 {
                for turn in 0..picked {
                    req["view"]["choice"]["order"][turn] = Value::Null;
                }
                // The opening draft needs no ledger at all.
                live = if round == 0 {
                    Live::default()
                } else {
                    resume()?
                };
                let rejoined = live.request(season, &req)?;
                assert_eq!(
                    rejoined["observation"]["choice"]["order"],
                    req["view"]["choice"]["order"]
                );
                let mut same = rejoined.clone();
                same["observation"]["choice"]["order"] = o["choice"]["order"].clone();
                if same["legal"] != got["legal"] || same["observation"] != got["observation"] {
                    return Err(format!("rejoin r{round} {log} {}", rejoined["status"]));
                }
                got = rejoined;
                bump(c, format!("rejoined.{:?}", turn.kind));
            }
            let obs = &got["observation"];
            let exchange = turn.kind == DecisionKind::Prep
                && o["self"]["command"]["effectId"] == "aceffect_band_94";
            // A draft can hide the availability of a newly rolled command.
            let covered = turn.kind != DecisionKind::Prep
                && live.book.as_ref().unwrap().unread.contains("/self/command/usable");
            assert_eq!(
                got["unknown"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("/self/command/usable")),
                exchange || covered,
                "round {round}, {:?}, seat {seat}", turn.kind
            );
            if covered {
                assert!(obs["self"]["command"]["usable"].is_null());
            }
            if exchange {
                let mut panel = req.clone();
                panel["view"]["allies"] = flow
                    .game
                    .players
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != seat)
                    .map(|(i, p)| json!({"seat":i,"lp":p.lp.max(0.),"alive":p.alive}))
                    .collect();
                let all = resume()?.request(season, &panel)?;
                if all["legal"] != source["legal"]
                    || all["observation"]["self"]["command"] != o["self"]["command"]
                {
                    return Err(format!(
                        "ally panel r{round} {} vs {}",
                        all["observation"]["self"]["command"], o["self"]["command"]
                    ));
                }
                bump(c, "panel");
            }
            if exchange && o["self"]["command"]["usable"] == true {
                bump(c, "noAllies");
            }
            check_frame(&got, &source, turn.kind, exchange, flow.game.team_life(), c)
                .map_err(|e| format!("r{round} {log} {e}"))?;
            if turn.kind == DecisionKind::Prep {
                check_preview(&got, o, c).map_err(|e| format!("r{round} {log} {e}"))?;
            }
            if turn.kind == DecisionKind::Card {
                for key in ["lp", "funds"] {
                    if obs["self"][key] != o["self"][key] {
                        return Err(format!("card {key} r{round} {log}: {}", obs["self"][key]));
                    }
                }
                let known = super::paired::check_card_bonds(&got, o)?;
                bump(c, format!("cardBonds.{known}"));
            }
            if turn.kind == DecisionKind::Card || turn.kind == DecisionKind::Band {
                assert_eq!(
                    o["choice"]["order"][o["choice"]["idx"].as_u64().unwrap() as usize],
                    seat
                );
                for idx in o["choice"]["taken"].as_array().into_iter().flatten() {
                    assert!(
                        !got["legal"]
                            .as_array()
                            .unwrap()
                            .contains(&json!(["pickCard", idx]))
                    );
                    bump(c, "taken");
                }
                for picked in o["choice"]["picks"].as_array().into_iter().flatten() {
                    assert!(
                        !got["legal"]
                            .as_array()
                            .unwrap()
                            .contains(&json!(["pickBand", picked["strategy"]]))
                    );
                    bump(c, "picked");
                }
            }
            assert!(obs["allies"].is_null());
            if round > 1
                && turn.kind == DecisionKind::Prep
                && log.is_empty()
                && o["self"]["overflowWarning"] == true
                && got["unknown"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("/self/roundGained"))
                && o["self"]["roundGained"].as_f64().is_some_and(|n| n > 0.)
            {
                bump(c, "hiddenGain");
            }
            if flow.game.players.iter().any(|p| !p.alive) {
                bump(c, "afterPeerOut");
            }
            if turn.kind == DecisionKind::Prep && o["self"]["deployField"] != "normal" {
                let side = o["self"]["deployField"].as_str().unwrap();
                bump(c, side);
                let group = flow
                    .game
                    .state
                    .boss_group_of(&flow.game.players[seat])
                    .unwrap();
                assert_eq!(group.players.len(), 2);
                assert_eq!(side, format!("boss{}", group.side));
                assert_eq!(obs["self"]["deployField"], side);
                if turned != round
                    && o["self"]["canArrange"] == true
                    && let Some(p) = o["self"]["board"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|p| p["kind"] == "chess")
                {
                    let dir = if p["dir"] == "LEFT" { "RIGHT" } else { "LEFT" };
                    a = json!(["turn", p["uid"], p["row"], p["col"], dir]);
                    let plan = live.request(
                        season,
                        &json!({
                            "op":"live_plan","game_id":"team","seat":seat,
                            "decision_id":got["decision_id"],"action":a
                        }),
                    )?;
                    let step = &plan["steps"][0];
                    for key in ["uid", "row", "col"] {
                        assert_eq!(step[key], p[key]);
                    }
                    assert_eq!(step["dir"], dir);
                    if old_side.is_some_and(|prev| prev != group.side) {
                        bump(c, "switched");
                    }
                    old_side = Some(group.side);
                    turned = round;
                    bump(c, format!("turn.{round}.{side}"));
                }
            }
            if o["choice"]["idx"].as_u64().unwrap_or_default() > 0 {
                bump(c, format!("late.{:?}", turn.kind))
            }
            log.push_str(&a.to_string());
            let cmd = json!({"op":"live_project","game_id":"team","seat":seat,"decision_id":got["decision_id"],"action":a});
            if !req["view"]["choice"]["taken"].is_null() {
                for idx in req["view"]["choice"]["taken"].as_array().unwrap() {
                    if o["choice"]["cards"][idx.as_u64().unwrap() as usize]["team"] == true {
                        bump(c, "priorTeamCard");
                    }
                }
            }
            if a[0] == "skipBand" {
                bump(c, "passes");
            }
            if a[0] == "end" && round % 2 == 0 {
                bump(c, "timeout");
            } else {
                projection = live
                    .request(season, &cmd)
                    .map_err(|e| format!("r{round} project {log} {e}"))?;
                previous_choice = o["choice"].clone();
                pending = json!({"decision_id":got["decision_id"],"action":a});
                req["confirm"] = pending.clone();
                let stale = live.request(season, &req)?;
                if stale["status"] != "waiting" {
                    return Err(format!("stale {a} {}", stale["status"]));
                }
                bump(c, "stale");
                if a[0] == "end" {
                    assert_eq!(projection["replay"]["seat"], seat);
                    let v = json!({"op":"live_view","game_id":"team","seats":4,"seat":seat,"mode":mode,"view":{"round":round,"battle":true},"confirm":pending.take()});
                    assert_eq!(projection["checks"], json!(["/battle"]));
                    bump(c, "checked");
                    let done = live.request(season, &v)?;
                    assert_eq!(done["status"], "confirmed");
                    bump(c, "receipts");
                }
            }
            bump(c, "decisions");
        }
        let raw = if a[0] == "deploy" || a[0] == "turn" {
            flow.game.plan_move(turn.seat, &a)?.action()
        } else {
            a
        };
        flow.step(turn.id, &raw)?;
    }
    Err("loop".into())
}
fn verify_counts(c: &Counts) {
    assert_eq!(c["receipts"] + c["timeout"], c["decisions"]);
    assert_eq!(c["stale"], c["receipts"]);
    assert_eq!(c["checked"], c["receipts"]);
    assert_eq!(c["resumes"], c["decisions"]);
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn four_seats_through_rescue_and_elimination() {
    let mut errors = 0;
    for mode in ["mode_multi_normal", "mode_multi_hard"] {
        let mut c = Counts::new();
        for seed in 1..=20 {
            let seat = (seed as usize / 2) % 4;
            if let Err(e) = run(season(), mode, seed, seat, &mut c) {
                eprintln!("STOP {mode} {seed} seat{seat} {:.500}", e);
                errors += 1
            }
        }

        for path in [
            "eliminated",
            "spectating",
            "afterPeerOut",
            "timeout",
            "late.Band",
            "late.Card",
            "rejoined.Band",
            "rejoined.Card",
            "taken",
            "picked",
            "unite",
            "noAllies",
        ] {
            assert!(c[path] > 0, "missing {path}");
        }
        assert_eq!(c["games"], 20);
        verify_counts(&c);
    }
    assert_eq!(errors, 0)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn paired_boss_sides() {
    // Lower the loss cap, boss HP and hidden threshold in this test so both pairings occur with four seats alive.
    let mut raw = season().raw().as_ref().clone();
    raw["config"]["lpCapPerRound"] = json!(1);
    raw["config"]["hiddenCore"]["multi"] = json!(0);
    for boss in raw["bosses"].as_object_mut().unwrap().values_mut() {
        for mode in ["mode_multi_normal", "mode_multi_hard"] {
            boss["bloodByMode"][mode] = json!(1);
        }
    }
    let local = Season {
        modes: simcore_season::gamedata::Modes::new(std::sync::Arc::new(raw)),
        pack: season().pack.clone(),
    };
    for mode in ["mode_multi_normal", "mode_multi_hard"] {
        let mut c = Counts::new();
        assert_eq!(local.modes.get(mode).unwrap().lp_cap_per_round(), 1);
        for seat in 0..4 {
            if let Err(e) = run(&local, mode, 1, seat, &mut c) {
                eprintln!("STOP boss {mode} seat{seat} {:.400}", e);
            }
        }

        assert_eq!(c["games"], 4);
        verify_counts(&c);
        assert_eq!(c["round.15"], 4);
        assert!(c["switched"] > 0);
        assert!(c["teamLife"] > 0);

        for round in [14, 15] {
            for side in ["bossL", "bossR"] {
                assert_eq!(c.get(&format!("turn.{round}.{side}")), Some(&2));
            }
        }
    }
}
