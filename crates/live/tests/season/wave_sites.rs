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

const ECHO: &str = "enemy_9023_acdums";

/// How far from a tile an enemy may be and still count as on it: a checkpoint is reached this near, so a slanted way
/// can cut that much off the tile beside a corner.
const REACH: f64 = 0.05 + 1e-6;
const MODES: [(&str, u8); 7] = [
    ("mode_single_1", 1),
    ("mode_single_20", 1),
    ("mode_single_funny", 1),
    // Three seats: a pair and one alone on every leader's field.
    ("mode_multi_funny", 3),
    ("mode_multi_normal", 3),
    ("mode_multi_hard", 3),
    ("mode_multi_abyss", 3),
];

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
}

fn tracks(season: &Season, spec: &Value, seconds: f32) -> Vec<Track> {
    let up = if spec["bossId"].is_null() { 0. } else { f64::from(BOARD_ROWS_ABOVE_BOSS) };
    let mut battle = Battle::prepare(spec, &season.pack).and_then(|b| b.build()).unwrap();
    let mut found = BTreeMap::new();
    // The unit each returned one carries on, and where every unit stood a frame ago.
    let mut same = BTreeMap::new();
    let mut last: BTreeMap<usize, (String, (f64, f64))> = BTreeMap::new();
    let exits = [(1. + up, 3.), (1. + up, 17.)];
    let frame = battle.frame();
    while battle.result().is_none() && battle.tick() < frame.wait(seconds) {
        battle.step().unwrap();
        let mut now = BTreeMap::new();
        for unit in battle.units().into_iter().filter(|unit| unit.enemy) {
            now.insert(unit.id, (unit.key.to_owned(), (unit.y + up, unit.x)));
        }
        let mut gone: Vec<_> = last.iter().filter(|(id, _)| up > 0. && !now.contains_key(id)).collect();
        for (&id, (key, at)) in &now {
            if !last.contains_key(&id) && !same.contains_key(&id) && !found.contains_key(&id) {
                let left = |(_, (k, p)): &(&usize, &(String, (f64, f64)))| {
                    k == key && exits.iter().any(|e| (p.0 - e.0).hypot(p.1 - e.1) < 0.5)
                };
                if let Some(i) = gone.iter().position(left).filter(|_| (at.0 - up - 5.).hypot(at.1 - 10.) < 0.5) {
                    let old = *gone.remove(i).0;
                    same.insert(id, *same.get(&old).unwrap_or(&old));
                }
            }
            let track = found.entry(*same.get(&id).unwrap_or(&id)).or_insert_with(|| Track {
                key: key.clone(),
                from: f64::from(battle.tick()) * frame.seconds,
                points: vec![],
            });
            track.points.push(*at);
        }
        last = now;
    }
    found.into_values().collect()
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

fn check(season: &Season, (mode, seats): (&str, u8)) {
    let gd = season.modes.get(mode).unwrap();
    let table = port().request(&json!({"op": "wave_sites", "mode": mode})).unwrap();
    // Whole games: one fight of each round, leader and number of seats, and every fight of all of them.
    let (mut fields, mut fights) = (BTreeMap::new(), vec![]);
    for seed in 0..10 {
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
    type Place = (i32, Option<String>, Option<bool>);
    let flights = |(round, leader, paired): &Place| -> Vec<&Value> {
        let here = |row: &&Value| row["round"] == *round && row["leader"] == json!(leader) && row["paired"] == json!(paired);
        array(&table["flights"]).iter().filter(here).collect()
    };
    for row in array(&table["flights"]) {
        let place = (row["round"].as_i64().unwrap() as i32, row["leader"].as_str().map(str::to_owned), row["paired"].as_bool());
        assert!(fields.contains_key(&place), "{mode}: no fight at {place:?}");
    }

    // Nobody on the board and only the flying groups and one summoned flyer: each flies its whole way.
    let picks = flying_picks(&gd);
    let flies = |key: &Value| gd.enemy(key.as_str().unwrap()).is_some_and(|e| e["isFlyEnemy"] == true);
    let mut flown = 0;
    for (place, spec) in &fields {
        let (round, leader, paired) = place;
        let wave = match leader {
            None => build_normal_wave(&gd, &mut Rng::new(0), &picks, *round),
            Some(id) => build_boss_wave(&gd, &mut Rng::new(0), &picks, *round, id).unwrap(),
        };
        let mut spec = spec.clone();
        assert_eq!(json!(wave.template_id), spec["waveId"]);
        let mut spawns: Vec<_> = wave.spawns.iter().filter(|s| s["tag"].is_null() && flies(&s["enemyKey"])).cloned().collect();
        let bounty = [json!({"card": {"enemyKey": "enemy_1005_yokai", "count": 1}})];
        let seat = spec["players"][0]["playerId"].as_str().unwrap().to_owned();
        for side in if *paired == Some(true) { &["L", "R"][..] } else { &["L"] } {
            spawns.extend(bounty_spawns(&gd, *round, &wave, &bounty, &seat, leader.as_ref().map(|_| *side)));
        }
        let drone = &season.pack.boss_branches(wave.template_id.as_deref().unwrap()).unwrap_or(&Value::Null)["boss_summon_enemy"][0][0];
        let mut routes = wave.routes.clone();
        if flights(place).iter().any(|row| row["source"] == "summon") {
            spawns.push(json!({"time": 0, "enemyKey": drone["enemyKey"], "count": 1, "interval": 1, "routeIndex": routes.len()}));
            routes.push(drone["route"].clone());
        }
        (spec["spawns"], spec["routes"], spec["timeLimit"]) = (json!(spawns), json!(routes), json!(400));
        for player in spec["players"].as_array_mut().unwrap() {
            (player["units"], player["commandReserves"]) = (json!([]), json!([]));
        }
        let rows = flights(place);
        let mut whole = BTreeSet::new();
        for track in tracks(season, &spec, 400.).iter().filter(|t| flies(&json!(t.key))) {
            let row = rows.iter().position(|row| covered(track, array(&row["cells"])) == Some(array(&row["cells"]).len()));
            whole.insert(row.unwrap_or_else(|| panic!("{mode} {place:?}: {} flies off the table", track.key)));
            flown += 1;
        }
        assert_eq!(whole.len(), rows.len(), "{mode} {place:?}: a way nobody flies");
    }

    // The games as they were played: operators may hold a flyer up, yet it stays over the tiles of one way.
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
            let along = |row: &&Value| track.points.iter().all(|&p| array(&row["cells"]).iter().any(|cell| on(cell, p)));
            assert!(rows.iter().any(along), "{mode} {place:?}: {} leaves its way", track.key);
            met += 1;
        }
    }

    // Parts and summons, with the leader at full life and below half.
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
        for share in [1., 0.4] {
            let mut spec = spec.clone();
            spec["boss"]["poolHp"] = json!((spec["boss"]["poolMax"].as_f64().unwrap() * share).round());
            let tracks = tracks(season, &spec, 130.);
            let first = tracks.iter().find(|t| boss["enemyKey"] == t.key).unwrap().from;
            // The clock of the table: the schedule's.
            let at = |track: &Track| track.from - first + boss["time"].as_f64().unwrap();
            let rows: Vec<_> = rows.iter().filter(|row| share < 0.5 || row["trigger"] != "leader_hp").collect();
            for track in tracks.iter().filter(|t| of("parts").iter().chain(&of("summons")).any(|row| row["enemy"] == t.key)) {
                let mine = array(&spec["spawns"]).iter().any(|s| s["enemyKey"] == track.key && s["tag"].is_null());
                let fits = |row: &&&Value| {
                    row["enemy"] == track.key
                        && (row["fixed"] == false || on(&row["cells"][0], track.points[0]))
                        && at(track) > row["time"].as_f64().unwrap_or(0.) - 0.25
                };
                assert!(mine && track.key != ECHO || rows.iter().any(fits), "{mode} {place:?}: {} at {:?}", track.key, track.points[0]);
                placed += 1;
            }
            for row in rows.iter().filter(|row| row["trigger"] == "start" || row["trigger"] == "leader_hp" && parts.contains(row)) {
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
