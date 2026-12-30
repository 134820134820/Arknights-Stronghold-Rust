//! Battles and whole matches over everything the season has. `fights` plays whole games in every kind of mode with a
//! policy that fills its board and prefers what no game has shown yet, takes the fights as the match sets them up, and then builds fights for the operators (each skill and module),
//! enemies, equipment, bonds and strategies still missing. It reads the season's own tables, so new content comes in by
//! itself. The same season and seed give the same fights.
use serde_json::{Value, json};
use simcore::field::FieldInput;
use simcore_match::{
    decision,
    flow::phases::{Boundary, DecisionKind, Flow},
    match_state::{Match, MatchOptions, Phase},
    player_state::Seat,
};
use simcore_model::rng::Rng;
use simcore_season::{Season, array, entries};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub type Names = BTreeSet<String>;

pub struct Fight {
    pub class: String,
    pub cap: u32,
    pub spec: Value,
}

/// (class, mode, seats, games)
pub const MODES: &[(&str, &str, u8, u32)] = &[
    ("solo 1", "mode_single_1", 1, 6),
    ("solo 10", "mode_single_10", 1, 6),
    ("solo 20", "mode_single_20", 1, 6),
    ("solo fast", "mode_single_funny", 1, 6),
    ("coop standard", "mode_multi_funny", 4, 2),
    ("coop normal", "mode_multi_normal", 4, 2),
    ("coop hard", "mode_multi_hard", 4, 2),
    ("coop abyss", "mode_multi_abyss", 4, 2),
];
/// What a leader fight is cut at: its pool would otherwise outlast these boards for an hour.
const LEADER_CAP: u32 = 150 * 20;
const FULL_CAP: u32 = 3700 * 30;

pub fn name(kind: &str, id: &Value) -> String {
    format!("{kind} {}", id.as_str().unwrap_or("?"))
}

/// What a unit of a battle spec brings: itself and its equipment.
pub fn unit_names(unit: &Value) -> Names {
    let mut out: Names = array(&unit["items"]).iter().map(|item| name("item", item)).collect();
    out.insert(if unit["kind"] == "token" {
        name("token", &unit["tokenId"])
    } else if unit["diy"].is_object() {
        name("brought", &unit["diy"]["charId"])
    } else {
        name("operator", &unit["chessId"])
    });
    let skill = &unit["skillIndex"];
    if unit["diy"].is_object() || skill.is_u64() {
        let (who, skill) = if skill.is_u64() { (&unit["chessId"], skill) } else { (&unit["diy"]["charId"], &unit["diy"]["skillIndex"]) };
        out.insert(format!("{} {skill}", name("skill", who)));
    }
    out
}

/// Everything a battle spec puts on the field, one name each.
pub fn content(spec: &Value) -> Names {
    let mut out = Names::new();
    for player in array(&spec["players"]) {
        array(&player["units"]).iter().for_each(|unit| out.extend(unit_names(unit)));
        for (id, bond) in entries(&player["bonds"]) {
            if bond["active"] == true {
                out.insert(format!("bond {id} {}", bond["tier"]));
            }
        }
        out.insert(name("strategy", &player["bandId"]));
        for effect in array(&player["playerEffects"]) {
            out.insert(name("effect", &effect["data"]["effectId"]));
        }
    }
    out.extend(array(&spec["spawns"]).iter().map(|s| name("enemy", &s["enemyKey"])));
    out
}

/// What an action would bring, in the words of `content`.
fn brings(frame: &Value, action: &Value) -> Option<String> {
    let seen = &frame["observation"];
    let card = |list: &Value| list[action[1].as_u64()? as usize].as_object().map(|c| c["id"].clone());
    match action[0].as_str()? {
        "pickBand" => Some(name("strategy", &action[1])),
        "pickCard" | "pickPersonalChoice" => Some(name("effect", &card(&seen["choice"]["cards"])?)),
        "buy" | "pickReward" => {
            let shop = &seen["self"]["shop"];
            let page = if shop["offer"].is_null() { shop } else { &shop["offer"] };
            let slot = &page["slots"][action[1].as_u64()? as usize];
            Some(name(if slot["kind"] == "item" { "item" } else { "operator" }, &slot["id"]))
        }
        _ => None,
    }
}

/// Placements of what is in hand.
pub fn deployments(o: &Value) -> Vec<Value> {
    let me = &o["self"];
    let mut out = vec![];
    for p in array(&me["moves"]) {
        if !array(&me["hand"]).iter().any(|h| h["uid"] == p["uid"]) {
            continue;
        }
        for (t, m) in array(&me["deployMap"]).iter().zip(array(&p["mask"])) {
            for (bit, d) in array(&me["directions"]).iter().enumerate() {
                if m.as_u64().unwrap_or(0) >> bit & 1 == 1 {
                    out.push(json!(["deploy", p["uid"], t["row"], t["col"], d]));
                }
            }
        }
    }
    out
}

/// A field's input as one battle spec.
pub fn spec_of(field: &FieldInput) -> Value {
    let mut spec = field.header().clone();
    spec["seed"] = json!(field.seed());
    spec["players"] = json!(field.players());
    spec["spawns"] = json!(field.spawns());
    spec
}

/// Fill the board, wear the equipment, spend the money; among equals take what is not in `seen`.
struct Policy<'a> {
    rng: Rng,
    seen: &'a Names,
}

impl Policy<'_> {
    fn chance(&mut self, odds: f64) -> bool {
        self.rng.draw() < odds
    }

    fn pick(&mut self, frame: &Value, list: &[&Value]) -> Value {
        let new: Vec<&Value> =
            list.iter().copied().filter(|a| brings(frame, a).is_some_and(|n| !self.seen.contains(&n))).collect();
        let from = if new.is_empty() { list } else { &new };
        from[(self.rng.draw() * from.len() as f64) as usize].clone()
    }

    fn choose(&mut self, frame: &Value, steps: u32) -> Value {
        let legal: Vec<&Value> = array(&frame["legal"]).iter().collect();
        let place = deployments(&frame["observation"]);
        let mut kinds = BTreeMap::<&str, Vec<&Value>>::new();
        for &a in legal.iter().chain(&place.iter().collect::<Vec<_>>()) {
            kinds.entry(a[0].as_str().unwrap()).or_default().push(a);
        }
        if let Some(rewards) = kinds.get("pickReward") {
            return self.pick(frame, rewards);
        }
        // A choice can hide `freeze`, as can a reward that does not fit the bench.
        if !kinds.contains_key("freeze") && frame["observation"]["self"]["shop"]["offer"].is_null() {
            return self.pick(frame, &legal);
        }
        if steps < 40 {
            for (kind, odds) in [
                ("deploy", 0.9),
                ("equip", 0.8),
                ("useCommand", 0.5),
                ("levelUp", 0.3),
                ("buy", 0.9),
                ("refresh", 0.5),
                ("sell", 0.25),
            ] {
                if let Some(list) = kinds.get(kind)
                    && self.chance(odds)
                {
                    return self.pick(frame, list);
                }
            }
        }
        let last = kinds.get("end").or(kinds.get("sell")).unwrap_or(&legal);
        self.pick(frame, last)
    }
}

/// Where a game stands when it sets up a fight, and the deployment map its seat saw last.
pub type OnFields<'a> = dyn FnMut(&[FieldInput], &Value) + 'a;

/// A whole game. The team's life is filled up before every fight, so that every game sees all rounds; with `tour` the
/// leaders follow the season's list (number `seed`) and fall at the first hit, so that the hidden round comes too.
pub fn play(
    season: &Season,
    (mode, seats): (&str, u8),
    seed: u32,
    seen: &Names,
    tour: bool,
    on_fields: &mut OnFields<'_>,
) -> Result<(), String> {
    let seats = (0..usize::from(seats)).map(|i| Seat::from_account(i, &json!({}))).collect::<Result<Vec<_>, _>>()?;
    let mut game = Match::new(season.modes.get(mode)?, MatchOptions { seed }, seats)?;
    if tour {
        for hidden in [false, true] {
            let gd = game.gd.clone();
            let ids: Vec<&str> = gd.boss_weights(hidden).iter().filter(|b| b.1 > 0.).map(|b| b.0).collect();
            let slot = if hidden { &mut game.state.hidden_boss_id } else { &mut game.state.boss_id };
            if slot.is_some() && !ids.is_empty() {
                *slot = Some(ids[seed as usize % ids.len()].into());
            }
        }
    }
    let mut flow = Flow::new(game)?;
    let mut policy = Policy { rng: Rng::new(seed), seen };
    let (mut map, mut at, mut steps) = (Value::Null, (0, 0), 0);
    loop {
        for p in flow.game.players.iter_mut().filter(|p| p.alive) {
            p.lp = 40.;
        }
        let decision = match flow.advance()? {
            Boundary::Decision(d) => Some(d),
            Boundary::Battle(_) => None,
            Boundary::Result(_) => {
                return Ok(());
            }
        };
        if let Some(d) = decision {
            let mut frame = decision::view(&flow.game, d.seat, d.kind)?;
            if d.kind == DecisionKind::Prep {
                if at != (flow.game.state.round, d.seat) {
                    (at, steps) = ((flow.game.state.round, d.seat), 0);
                }
                steps += 1;
            }
            let action = policy.choose(&frame, steps);
            if !frame["observation"]["self"]["deployMap"].is_null() {
                map = frame["observation"]["self"]["deployMap"].take();
            }
                if action[0] == "deploy" {
                let step = flow.game.plan_move(d.seat, &action)?;
                flow.step(d.id, &step.action())?;
            } else {
                flow.step(d.id, &action)?;
            }
                continue;
        }
        if let Boundary::Battle(fields) = flow.clone().advance()? {
            on_fields(fields, &map);
        }
        if tour && flow.game.state.phase == Phase::FinalAssault {
            flow.game.state.boss_pool["maxHp"] = json!(1);
            flow.game.state.hidden_layer_sum = 1e9;
        }
        flow.fight(&season.pack)?;
        }
}

fn stage(spec: &Value, last: i32) -> &'static str {
    match spec["kind"].as_str() {
        Some("boss") => "leader",
        Some("hidden") => "hidden",
        Some("unite") => "unite",
        _ => match f64::from(spec["round"].as_i64().unwrap_or(1) as i32) / f64::from(last) {
            x if x <= 0.3 => "early",
            x if x <= 0.65 => "middle",
            _ => "late",
        },
    }
}

/// A normal fight of a game with the tiles of its map: what the built fights stand on.
struct Ground {
    spec: Value,
    tiles: Value,
}

fn toured(season: &Season, jobs: usize, seed: u32) -> Result<(Vec<Fight>, Vec<Ground>), String> {
    let mut plan = vec![];
    for round in 0..MODES.iter().map(|m| m.3).max().unwrap() {
        plan.extend(MODES.iter().filter(|m| round < m.3).map(|m| (*m, round)));
    }
    let (mut seen, mut fights, mut grounds) = (Names::new(), vec![], vec![]);
    // Each batch prefers what the ones before it have not shown.
    for batch in plan.chunks(8) {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut played = std::thread::scope(|s| {
            let hs: Vec<_> = (0..jobs)
                .map(|_| {
                    s.spawn(|| {
                        let mut out = vec![];
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(&((class, mode, seats, _), n)) = batch.get(i) else { return out };
                            let seed = 100 * seed + n + 1;
                            let last = season.modes.get(mode).unwrap().last_round();
                            let (mut specs, mut ground) = (vec![], None);
                            let done = play(season, (mode, seats), seed, &seen, true, &mut |fields, map| {
                                for field in fields {
                                    let spec = spec_of(field);
                                    let stage = stage(&spec, last);
                                    if stage == "middle" && seats == 1 {
                                        ground = Some(Ground { spec: spec.clone(), tiles: map.clone() });
                                    }
                                    let leader = matches!(stage, "leader" | "hidden");
                                    specs.push(Fight {
                                        class: format!("{class}, {stage}"),
                                        cap: if leader { LEADER_CAP } else { FULL_CAP },
                                        spec,
                                    });
                                }
                            });
                            out.push((i, done.map(|_| (specs, ground)).map_err(|e| format!("{mode} seed {seed}: {e}"))));
                        }
                    })
                })
                .collect();
            hs.into_iter().flat_map(|h| h.join().unwrap()).collect::<Vec<_>>()
        });
        played.sort_by_key(|p| p.0);
        for (_, game) in played {
            let (specs, ground) = game?;
            specs.iter().for_each(|f| seen.extend(content(&f.spec)));
            fights.extend(specs);
            grounds.extend(ground);
        }
    }
    Ok((fights, grounds))
}

/// One way to field an operator.
struct Entry {
    unit: Value,
    ranged: bool,
}

/// Every operator of the season at both ranks, each skill and module at least once; the operators a player brings
/// himself included.
fn roster(season: &Season, pack: &Value) -> Vec<Entry> {
    let raw = season.raw();
    let mut out = vec![];
    for (id, chess) in entries(&raw["chess"]) {
        if chess["isDiy"] == true {
            continue;
        }
        let table = &pack["units"][id];
        let (skills, modules) = (array(&table["skills"]), array(&table["modules"]));
        for i in 0..skills.len().max(modules.len()).max(1) {
            let mut unit = json!({"kind": "chess", "chessId": id, "potential": 6, "cultivate": 3});
            for (key, list) in [("skillIndex", skills), ("moduleId", modules)] {
                if let Some(value) = list.get(i % list.len().max(1)).filter(|v| !v.is_null()) {
                    unit[key] = value.clone();
                }
            }
            out.push(Entry { unit, ranged: chess["position"] == "RANGED" });
        }
    }
    for (group, chars) in entries(&pack["diy"]) {
        for (id, row) in entries(chars) {
            let ranged = raw["backups"]["units"][id]["position"] == "RANGED";
            let picks: Vec<(&String, &String)> =
                entries(&row["choices"]).flat_map(|(skill, m)| entries(m).map(move |(module, _)| (skill, module))).collect();
            let skills: BTreeSet<_> = picks.iter().map(|p| p.0).collect();
            let modules: BTreeSet<_> = picks.iter().map(|p| p.1).collect();
            for i in 0..skills.len().max(modules.len()) {
                let skill = skills.iter().nth(i % skills.len()).unwrap();
                let of_skill: Vec<_> = picks.iter().filter(|p| p.0 == *skill).collect();
                let module = of_skill[i % of_skill.len()].1;
                let mut diy = json!({"charId": id, "skillIndex": skill.parse::<u32>().unwrap()});
                if module != "none" {
                    diy["uniEquipId"] = json!(module);
                }
                let unit = json!({"kind": "chess", "chessId": group, "diy": diy, "potential": 6});
                out.push(Entry { unit, ranged });
            }
        }
    }
    out
}

/// The enemies the season can send: those its waves, factions, leaders and cards name.
pub fn enemies(season: &Season) -> Names {
    fn walk(v: &Value, known: &Value, out: &mut Names) {
        match v {
            Value::String(s) if known[s].is_object() => {
                out.insert(s.clone());
            }
            Value::Array(list) => list.iter().for_each(|v| walk(v, known, out)),
            Value::Object(map) => map.iter().for_each(|(k, v)| {
                if known[k].is_object() {
                    out.insert(k.clone());
                }
                walk(v, known, out);
            }),
            _ => {}
        }
    }
    let (raw, mut out) = (season.raw(), Names::new());
    for table in ["waves", "factions", "bosses", "choices", "effects"] {
        walk(&raw[table], &raw["enemies"], &mut out);
    }
    for (id, _) in entries(&raw["waves"]) {
        if let Some(branches) = season.pack.boss_branches(id) {
            walk(branches, &raw["enemies"], &mut out);
        }
    }
    out
}

fn built(season: &Season, mut roster: Vec<Entry>, grounds: &[Ground], seed: u32) -> Vec<Fight> {
    const UNITS: usize = 9;
    let raw = season.raw();
    let mut rng = Rng::new(seed + 1);
    for i in (1..roster.len()).rev() {
        roster.swap(i, (rng.draw() * (i + 1) as f64) as usize);
    }
    let enemies: Vec<_> = enemies(season).into_iter().collect();
    let items: Vec<_> = entries(&raw["items"]).map(|i| i.0).collect();
    let bonds: Vec<_> = entries(&raw["bonds"]).collect();
    let bands: Vec<_> = entries(&raw["bands"]).collect();
    let (mut left, mut fights) = (roster, vec![]);
    let (mut enemy, mut item) = (0, 0);
    while !left.is_empty() || enemy < enemies.len() {
        let n = fights.len();
        let ground = &grounds[n % grounds.len()];
        let mut spec = ground.spec.clone();
        spec["seed"] = json!(n + 1);
        spec["fieldId"] = json!(format!("built {n}"));
        let mut tiles: Vec<&Value> = array(&ground.tiles).iter().collect();
        let mut units = vec![];
        while units.len() < UNITS {
            let fits = |t: &Value, ranged: bool| ranged || t["position"] != "ranged";
            let Some((at, tile)) = left.iter().enumerate().take(60).find_map(|(at, e)| {
                let free: Vec<_> = (0..tiles.len()).filter(|&t| fits(tiles[t], e.ranged)).collect();
                (!free.is_empty()).then(|| (at, free[(rng.draw() * free.len() as f64) as usize]))
            }) else {
                break;
            };
            let (tile, mut unit) = (tiles.swap_remove(tile), left.remove(at).unit);
            unit["uid"] = json!(units.len() + 1);
            unit["row"] = tile["row"].clone();
            unit["col"] = tile["col"].clone();
            unit["dir"] = json!(["RIGHT", "RIGHT", "UP", "DOWN"][(rng.draw() * 4.) as usize]);
            unit["items"] = json!([items[item % items.len()], items[(item + 1) % items.len()]]);
            item += 2;
            units.push(unit);
        }
        let player = &mut spec["players"][0];
        let (band, row) = bands[n % bands.len()];
        player["bandId"] = json!(band);
        player["commandEffectId"] = row["effectId"].clone();
        player["units"] = json!(units);
        for (i, (id, bond)) in bonds.iter().enumerate() {
            // A third of the bonds each time, at each of their steps in turn.
            let steps = array(&bond["thresholds"]);
            let tier = 1 + n / 3 % steps.len().max(1);
            let on = i % 3 == n % 3;
            player["bonds"][*id] = if on {
                json!({"count": steps.get(tier - 1), "active": true, "tier": tier, "layers": 40})
            } else {
                json!({"count": 0, "active": false, "tier": 0, "layers": 0})
            };
        }
        let route = |fly: bool| {
            let motion = if fly { "FLY" } else { "WALK" };
            array(&spec["routes"]).iter().position(|r| r["motion"] == motion && r["start"] != r["end"]).unwrap_or(0)
        };
        let owner = spec["players"][0]["playerId"].clone();
        let spawns: Vec<Value> = (0..6)
            .map(|i| {
                let key = &enemies[(enemy + i) % enemies.len()];
                let count = if raw["enemies"][key]["rank"] == "BOSS" { 1 } else { 3 };
                json!({"time": 1. + 4. * i as f64, "enemyKey": key, "count": count, "interval": 3.,
                    "routeIndex": route(raw["enemies"][key]["isFlyEnemy"] == true), "actionIndex": i,
                    "mods": {"hpMul": 3., "atkMul": 1., "speedMul": 1.}, "ownerPlayerId": owner})
            })
            .collect();
        enemy += 6;
        spec["spawns"] = json!(spawns);
        fights.push(Fight { class: "built, all content".into(), cap: 120 * 30, spec });
    }
    fights
}

/// The fights, and the names of all that has to stand on the field in one of them. Another `seed` gives other fights.
pub fn fights(season: &Season, data: &Path, jobs: usize, seed: u32) -> Result<(Vec<Fight>, Names), String> {
    let file = std::fs::read(data.join("battle.json")).map_err(|e| e.to_string())?;
    let pack: Value = serde_json::from_slice(&file).map_err(|e| e.to_string())?;
    let (mut all, grounds) = toured(season, jobs, seed)?;
    let roster = roster(season, &pack);
    let wanted = wanted(season, &roster);
    all.extend(built(season, roster, &grounds, seed));
    Ok((all, wanted))
}

fn wanted(season: &Season, roster: &[Entry]) -> Names {
    let raw = season.raw();
    let mut out: Names = roster.iter().flat_map(|e| unit_names(&e.unit)).collect();
    out.extend(enemies(season).iter().map(|e| format!("enemy {e}")));
    out.extend(entries(&raw["items"]).map(|i| format!("item {}", i.0)));
    out.extend(entries(&raw["bands"]).map(|b| format!("strategy {}", b.0)));
    for (id, bond) in entries(&raw["bonds"]) {
        out.extend((1..=array(&bond["thresholds"]).len()).map(|tier| format!("bond {id} {tier}")));
    }
    out
}
