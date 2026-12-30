//! Fights of every round and leader against the table: each flying enemy has to fly a listed way from end to end, each
//! listed way has to be flown, and every part and summon has to appear where and when its row says.
use super::{
    cover::{self, Names, spec_of},
    open, port,
};
use serde_json::{Value, json};
use simcore::engine::Battle;
use simcore_match::{
    board::BOARD_ROWS_ABOVE_BOSS,
    waves::{bounty_spawns, build_boss_wave, build_normal_wave},
};
use simcore_model::rng::Rng;
use simcore_season::{Season, array, entries, gamedata::GameData};
use std::collections::{BTreeMap, BTreeSet};

use simcore_model::{grid::Tile, route::RouteRow};
fn tile(at: &Value) -> Result<Tile, String> {
    match (at[0].as_i64(), at[1].as_i64()) {
        (Some(row), Some(col)) => Ok((row as i32, col as i32)),
        _ => Err(format!("{at} is not a tile")),
    }
}

const ECHO: &str = "enemy_9023_acdums";

/// How far from a tile an enemy may be and still count as on it: a checkpoint is reached this near, so a slanted way
/// can cut that much off the tile beside a corner.
const REACH: f64 = 0.05 + 1e-6;
const MODES: [(&str, u8); 8] = [
    ("mode_training_2", 1),
    ("mode_single_1", 1),
    ("mode_single_20", 1),
    ("mode_single_funny", 1),
    // Three seats: a pair and one alone on every leader's field.
    ("mode_multi_funny", 3),
    ("mode_multi_normal", 3),
    ("mode_multi_hard", 3),
    ("mode_multi_abyss", 3),
];

/// Where an enemy was, frame by frame, in tiles of the deployment map, and when the fight first showed it. One that comes
/// back from its first exit of a leader's field is a new unit there and stays the same track here.
/// A schedule that draws a flying enemy every round.
fn flying_picks(gd: &GameData) -> Value {
    let entry = entries(&gd.factions()["entries"]).map(|(_, e)| e).find(|e| e["fly"] == true).unwrap();
    let pick = json!({"key": entry["key"], "normal": entry["N"][0]["key"], "elite": entry["E"][0]["key"], "fly": true});
    json!({"picks": vec![pick; 256]})
}

/// Where an enemy was, frame by frame, in tiles of the deployment map, and when the fight first showed it. One that comes
/// back from its first exit of a leader's field is a new unit there and stays the same track here.
struct Track {
    key: String,
    from: f64,
    points: Vec<(f64, f64)>,
    /// The points up to where something first led it off its way, and again from its return after an exit.
    own: Vec<(f64, f64)>,
    led: bool,
    leader: f64,
}

fn tracks(season: &Season, spec: &Value, seconds: f32) -> Vec<Track> {
    watch(season, spec, seconds, |_| {})
}

fn watch(season: &Season, spec: &Value, seconds: f32, mut before: impl FnMut(&mut Battle)) -> Vec<Track> {
    let up = if spec["bossId"].is_null() { 0. } else { f64::from(BOARD_ROWS_ABOVE_BOSS) };
    let mut battle = Battle::prepare(spec, &season.pack).and_then(|b| b.build()).unwrap();
    let mut found: BTreeMap<usize, Track> = BTreeMap::new();
    // The unit each returned one carries on, and where every unit stood a frame ago.
    let mut same = BTreeMap::new();
    let mut last: BTreeMap<usize, (String, (f64, f64))> = BTreeMap::new();
    let branches = spec["waveId"].as_str().and_then(|id| season.pack.boss_branches(id)).unwrap_or(&Value::Null);
    let ways = entries(branches).flat_map(|(_, waves)| array(waves)).flat_map(array).map(|spawn| &spawn["route"]);
    let ends = array(&spec["routes"]).iter().chain(ways).filter_map(|way| tile(&way["end"]).ok());
    let exits: BTreeSet<Tile> = ends.collect();
    let boss = array(&spec["spawns"]).iter().find(|s| s["tag"] == "boss").map_or(&Value::Null, |s| &s["enemyKey"]);
    let mut leader = 1f64;
    let frame = battle.frame();
    while battle.result().is_none() && battle.tick() < frame.wait(seconds) {
        before(&mut battle);
        battle.step().unwrap();
        let mut now = BTreeMap::new();
        for unit in battle.units().into_iter().filter(|unit| unit.enemy) {
            if unit.key == boss.as_str().unwrap_or_default() {
                leader = leader.min(unit.hp / unit.max_hp);
            }
            now.insert(unit.id, (unit.key.to_owned(), (unit.y + up, unit.x)));
        }
        let mut gone: Vec<_> = last.iter().filter(|(id, _)| up > 0. && !now.contains_key(id)).collect();
        for (&id, (key, at)) in &now {
            if !last.contains_key(&id) && !same.contains_key(&id) && !found.contains_key(&id) {
                let left = |(_, (k, p)): &(&usize, &(String, (f64, f64)))| {
                    k == key && exits.iter().any(|e| (p.0 - up - f64::from(e.0)).hypot(p.1 - f64::from(e.1)) < 0.5)
                };
                if let Some(i) = gone.iter().position(left).filter(|_| (at.0 - up - 5.).hypot(at.1 - 10.) < 0.5) {
                    let old = *gone.remove(i).0;
                    let first = *same.get(&old).unwrap_or(&old);
                    same.insert(id, first);
                    found.get_mut(&first).unwrap().led = false;
                }
            }
            let track = found.entry(*same.get(&id).unwrap_or(&id)).or_insert_with(|| Track {
                key: key.clone(),
                from: f64::from(battle.tick()) * frame.seconds,
                points: vec![],
                own: vec![],
                led: false,
                leader,
            });
            track.points.push(*at);
            track.led |= battle.led_off_route(id);
            if !track.led {
                track.own.push(*at);
            }
        }
        last = now;
    }
    found.into_values().collect()
}

/// Nobody on the board, and no tile marked by a strategy.
fn emptied(spec: &Value) -> Value {
    let mut spec = spec.clone();
    for player in spec["players"].as_array_mut().unwrap() {
        for list in ["units", "commandReserves", "commandMarks"] {
            player[list] = json!([]);
        }
    }
    spec
}

fn on(cell: &Value, (row, col): (f64, f64)) -> bool {
    let near = |at: &Value, x: f64| (x - at.as_f64().unwrap()).abs() <= 0.5 + REACH;
    near(&cell[0], row) && near(&cell[1], col)
}

/// How many tiles of the way the enemy covered one after another, or none if it left the way.
fn covered(track: &Track, cells: &[Value]) -> Option<usize> {
    let mut at = 0;
    for &point in &track.points {
        // A slanted way can cross a tile's corner between two frames.
        at += (0..=2).find(|skip| cells.get(at + skip).is_some_and(|cell| on(cell, point)))?;
    }
    Some(at + 1)
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn every_flight_and_part_is_where_the_fights_put_it() {
    let season = open();
    std::thread::scope(|scope| {
        for mode in MODES {
            let season = &season;
            scope.spawn(move || check(season, mode));
        }
    });
}

#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn an_enemy_back_from_any_exit_is_no_new_one() {
    let season = open();
    let ends = [[2, 2], [1, 3], [1, 17]];
    let routes: Vec<_> = ends.iter().map(|end| json!({"motion": "FLY", "start": [2, 10], "end": end})).collect();
    let mut spec = json!({
        "version": "act3autochess@V3_1_1", "stageId": "act3autochess_m01", "seed": 267030, "kind": "boss", "round": 14,
        "waveId": "act3autochess_h07_09_s", "rect": {"r0": 0, "r1": 5, "c0": 0, "c1": 20}, "timeLimit": 200,
        "bossId": "boss_9", "boss": {"poolMax": 996_000, "poolHp": 996_000},
        "players": [{"playerId": "ai_0", "seat": 0, "side": "L", "units": []}],
        "spawns": [{"enemyKey": "enemy_9035_acspider", "tag": "boss", "routeIndex": 3, "time": 0, "count": 1}],
        "routes": routes
    });
    let stand = json!({"motion": "WALK", "start": [3, 10], "end": [3, 10], "steps": [{"t": "wait", "s": 999}]});
    spec["routes"].as_array_mut().unwrap().push(stand);
    for (i, time) in [(0, 0), (1, 60), (2, 120)] {
        let spawn = json!({"enemyKey": "enemy_1005_yokai", "routeIndex": i, "time": time, "count": 1});
        spec["spawns"].as_array_mut().unwrap().push(spawn);
    }
    let mut tracks = tracks(&season, &spec, 180.);
    tracks.retain(|track| track.key == "enemy_1005_yokai");
    assert_eq!(tracks.len(), ends.len());
    for (track, [row, col]) in tracks.iter().zip(ends) {
        let near = |to: (i32, i32)| track.points.iter().position(|&p| on(&json!([to.0 + BOARD_ROWS_ABOVE_BOSS, to.1]), p));
        assert!(near((row, col)).unwrap() < near((5, 10)).unwrap());
    }
}

type Place = (i32, Option<String>, Option<bool>);

fn place(row: &Value) -> Place {
    (row["round"].as_i64().unwrap() as i32, row["leader"].as_str().map(str::to_owned), row["paired"].as_bool())
}

/// What leads flyers off: a tile marked by a strategy, an operator's lure, and one in the air who holds them.
#[test]
#[ignore = "needs the season data: set SIMCORE_DATA"]
fn a_flyer_led_off_its_way_comes_back_to_the_same_exit() {
    let season = open();
    // Corner to corner: a step aside is off the way.
    let route = json!({"motion": "FLY", "start": [9, 9], "end": [9, 3], "checkpoints": [[12, 6]]});
    let cells: Vec<_> = RouteRow::from_record(&route).flight().unwrap().concat().iter().map(|at| json!([at.0, at.1])).collect();
    let operator = |chess: &str, (row, col): Tile, skill: i32| {
        json!([{"uid": 1, "kind": "chess", "chessId": chess, "row": row, "col": col, "dir": "RIGHT", "items": [],
            "skillIndex": skill, "potential": 6, "cultivate": 3}])
    };
    let mark = json!([{"row": 11, "col": 7, "tag": "eff_band19", "id": 1, "round": 13, "prepApplied": true}]);
    for (what, units, marks) in [
        ("nothing", json!([]), json!([])),
        ("fear", json!([]), mark),
        ("lure", operator("chess_char_5_07_a", (10, 4), 2), json!([])),
        ("hold", operator("chess_char_3_06_a", (10, 8), 1), json!([])),
    ] {
        let spec = json!({
            "version": "act3autochess@V3_1_1", "modeId": "mode_multi_funny", "stageId": "act3autochess_m03", "seed": 267030,
            "kind": "normal", "round": 13, "timeLimit": 400, "rect": {"r0": 9, "r1": 12, "c0": 0, "c1": 10},
            "players": [{"playerId": "ai_0", "seat": 0, "side": "L", "units": units, "bonds": {}, "commandMarks": marks,
                "commandEffectId": if what == "fear" { json!("aceffect_band_110") } else { Value::Null }}],
            // It shoots, which gives the healer in the air somebody to heal.
            "spawns": [{"enemyKey": "enemy_1041_lazerd_2", "routeIndex": 0, "time": 0, "count": 40, "interval": 1}],
            "enemyOverrides": {"enemy_1041_lazerd_2": {"stats": {"atk": 20, "maxHp": 10_000_000}}},
            "routes": [route]
        });
        let tracks = tracks(&season, &spec, 400.);
        assert_eq!(tracks.len(), 40, "{what}");
        let over = |points: &[(f64, f64)]| points.iter().all(|&p| cells.iter().any(|cell| on(cell, p)));
        for track in &tracks {
            assert!(over(&track.own), "{what}");
            assert!(on(&json!([9, 3]), *track.points.last().unwrap()), "{what}");
            assert_eq!(track.led, track.own.len() < track.points.len(), "{what}");
        }
        assert_eq!(tracks.iter().any(|t| t.led), what != "nothing", "{what}");
        assert_eq!(tracks.iter().any(|t| !over(&t.points)), ["fear", "lure"].contains(&what), "{what}");
    }
}

fn check(season: &Season, (mode, seats): (&str, u8)) {
    let gd = season.modes.get(mode).unwrap();
    let table = port().request(&json!({"op":"wave_sites","mode":mode})).unwrap();
    // Whole games: one fight of each round, leader and number of seats, and every fight of all of them.
    let (mut fields, mut fights) = (BTreeMap::new(), vec![]);
    for seed in 0..60 {
        let known = |row: &Value| fields.contains_key(&place(row));
        if seed >= 10 && array(&table["flights"]).iter().all(known) {
            break;
        }
        cover::play(season, (mode, seats), seed, &Names::new(), true, &mut |now, _| {
            for field in now {
                let spec = spec_of(field);
                if spec["kind"] != "unite" {
                    let leader = spec["bossId"].as_str().map(str::to_owned);
                    let paired = (leader.is_some() && seats > 1).then(|| array(&spec["players"]).len() == 2);
                    let place = (spec["round"].as_i64().unwrap() as i32, leader, paired);
                    fields.entry(place.clone()).or_insert_with(|| spec.clone());
                    fights.push((place, spec));
                }
            }
        })
        .unwrap();
    }
    let flights = |(round, leader, paired): &Place| -> Vec<&Value> {
        let here = |row: &&Value| row["round"] == *round && row["leader"] == json!(leader) && row["paired"] == json!(paired);
        array(&table["flights"]).iter().filter(here).collect()
    };
    for row in array(&table["flights"]) {
        let place = place(row);
        assert!(fields.contains_key(&place), "{mode}: no fight at {place:?}");
    }

    // Nobody on the board and only the flying groups and one summoned flyer: each flies its whole way.
    let picks = flying_picks(&gd);
    let flies = |key: &Value| gd.enemy(key.as_str().unwrap()).is_some_and(|e| e["isFlyEnemy"] == true);
    let mut flown = 0;
    for (place, spec) in &fields {
        let (round, leader, _) = place;
        let wave = match leader {
            None => build_normal_wave(&gd, &mut Rng::new(0), &picks, *round),
            Some(id) => build_boss_wave(&gd, &mut Rng::new(0), &picks, *round, id).unwrap(),
        };
        let mut spec = emptied(spec);
        assert_eq!(json!(wave.template_id), spec["waveId"]);
        let mut spawns: Vec<_> = wave.spawns.iter().filter(|s| s["tag"].is_null() && flies(&s["enemyKey"])).cloned().collect();
        let bounty = [json!({"card": {"enemyKey": "enemy_1005_yokai", "count": 1}})];
        let seat = spec["players"][0]["playerId"].as_str().unwrap().to_owned();
        spawns.extend(bounty_spawns(&gd, *round, &wave, &bounty, &seat));
        let drone = &season.pack.boss_branches(wave.template_id.as_deref().unwrap()).unwrap_or(&Value::Null)["boss_summon_enemy"][0][0];
        let mut routes = wave.routes.clone();
        if flights(place).iter().any(|row| row["source"] == "summon") {
            spawns.push(json!({"time": 0, "enemyKey": drone["enemyKey"], "count": 1, "interval": 1, "routeIndex": routes.len()}));
            routes.push(drone["route"].clone());
        }
        (spec["spawns"], spec["routes"], spec["timeLimit"]) = (json!(spawns), json!(routes), json!(400));
        let rows = flights(place);
        let mut whole = BTreeSet::new();
        for track in tracks(season, &spec, 400.).iter().filter(|t| flies(&json!(t.key))) {
            let row = rows.iter().position(|row| covered(track, array(&row["cells"])) == Some(array(&row["cells"]).len()));
            whole.insert(row.unwrap_or_else(|| panic!("{mode} {place:?}: {} flies off the table", track.key)));
            flown += 1;
        }
        assert_eq!(whole.len(), rows.len(), "{mode} {place:?}: a way nobody flies");
    }

    let mut met = 0;
    for (place, spec) in &fights {
        let rows = flights(place);
        let mut keys = BTreeSet::new();
        for spawn in array(&spec["spawns"]).iter().filter(|s| (s["tag"].is_null() || s["tag"] == "bounty") && flies(&s["enemyKey"])) {
            keys.insert(spawn["enemyKey"].as_str().unwrap());
        }
        if rows.iter().any(|row| row["source"] == "summon") {
            keys.insert("enemy_1005_yokai");
        }
        for track in tracks(season, spec, 130.).iter().filter(|t| keys.contains(t.key.as_str())) {
            let along = |row: &&Value| track.own.iter().all(|&p| array(&row["cells"]).iter().any(|cell| on(cell, p)));
            assert!(rows.iter().any(along), "{mode} {place:?}: {} leaves its way", track.key);
            met += 1;
        }
    }

    // Parts and summons: with the leader at full life and below half, then with nobody to stop those who walk out and the
    // leader losing its life halfway.
    let mut placed = 0;
    for (place, spec) in fields.iter().filter(|((_, leader, _), _)| leader.is_some()) {
        let (_, leader, paired) = place;
        let leader = leader.as_deref().unwrap();
        let of = |list: &str| array(&table[list][leader]).iter().filter(|row| row["paired"] == json!(paired)).collect::<Vec<_>>();
        let (parts, rows) = (of("parts"), [of("parts"), of("summons")].concat());
        let boss = array(&spec["spawns"]).iter().find(|s| s["tag"] == "boss").unwrap();
        for key in array(&season.pack.enemies().records()[boss["enemyKey"].as_str().unwrap()]["ability"]["spawnKeys"]) {
            // The shell the helm fires at an operator is not somebody to place against.
            assert!(rows.iter().any(|row| row["enemy"] == *key) || key == "enemy_9016_acstmr", "{leader} also brings {key}");
        }
        for (share, alone) in [(1., false), (0.4, false), (1., true)] {
            let mut spec = if alone { emptied(spec) } else { spec.clone() };
            spec["boss"]["poolHp"] = json!((spec["boss"]["poolMax"].as_f64().unwrap() * share).round());
            let max = spec["boss"]["poolMax"].as_f64().unwrap();
            let tracks = watch(season, &spec, 130., |battle| {
                if alone && battle.tick() == battle.frame().wait(65.) {
                    battle.set_match_pool_hp((max * 0.4).round()).unwrap();
                }
            });
            let first = tracks.iter().find(|t| boss["enemyKey"] == t.key).unwrap().from;
            // The clock of the table: the schedule's.
            let at = |track: &Track| track.from - first + boss["time"].as_f64().unwrap();
            for track in tracks.iter().filter(|t| of("parts").iter().chain(&of("summons")).any(|row| row["enemy"] == t.key)) {
                let mine = array(&spec["spawns"]).iter().any(|s| s["enemyKey"] == track.key && s["tag"].is_null());
                let fits = |row: &&Value| {
                    row["enemy"] == track.key
                        && (row["fixed"] == false || on(&row["cells"][0], track.points[0]))
                        && row["hp_ratio"].as_f64().is_none_or(|half| track.leader <= half)
                        && at(track) > row["time"].as_f64().unwrap_or(0.) - 0.25
                };
                assert!(mine && track.key != ECHO || rows.iter().any(fits), "{mode} {place:?}: {} at {:?}", track.key, track.points[0]);
                placed += 1;
            }
            let due = |row: &&&Value| row["trigger"] == "start" || share < 0.5 && row["trigger"] == "leader_hp" && parts.contains(row);
            for row in rows.iter().filter(due) {
                let time = row["time"].as_f64().unwrap_or(0.);
                // A schedule runs a second behind its own times after a hundred of them.
                // The ordinary mech's plates take up to 0.5 s to be looked for and 2.5 s to be cast.
                let late = if row["trigger"] == "leader_hp" { 3.1 } else { 1.5 };
                let here = |t: &Track| row["enemy"] == t.key && on(&row["cells"][0], t.points[0]) && (at(t) - time).abs() < late;
                assert!(tracks.iter().any(here), "{mode} {place:?}: no {row}");
            }
        }
    }
    println!("{mode}: {} fields, {flown} whole flights, {met} flights in {} fights, {placed} parts and summons", fields.len(), fights.len());
}
