//! Where the flying enemies of a mode pass and where its leaders' parts and summons appear. All of it is set by
//! the round and the leader, before any draw; tiles are those of a seat's `deployMap`.
use crate::enemy_traits::digest;
use serde_json::{Map, Value, json};
use simcore_match::{
    board::BOARD_ROWS_ABOVE_BOSS,
    waves::{Wave, bounty_spawns, build_boss_wave, build_normal_wave, gate_of},
};
use simcore_model::{grid::Tile, rng::Rng, route::RouteRow};
use simcore_season::{Season, array, entries, gamedata::GameData};

const ECHO: &str = "enemy_9023_acdums";
const PLATE: &str = "enemy_9027_acfnca";
/// The rows of a leader's field, the top ones of the board.
const FIELD_ROWS: usize = 6;

pub fn table(season: &Season, mode: &str) -> Result<Value, String> {
    let gd = season.modes.get(mode)?;
    let picks = flying_picks(&gd)?;
    let (mut flights, mut parts, mut summons) = (vec![], Map::new(), Map::new());
    for round in 1..=gd.hidden_round().unwrap_or(gd.last_round()) {
        let config = gd.round_cfg(round).ok_or("the mode lacks a round")?;
        let leaders: Vec<_> = entries(&config["bossTemplates"]).map(|(id, _)| id.as_str()).collect();
        if leaders.is_empty() {
            let field = Field { season, gd: &gd, round, leader: None, paired: None };
            field.flights(&build_normal_wave(&gd, &mut Rng::new(0), &picks, round), &mut flights)?;
        }
        for leader in leaders {
            // Two co-op seats share a field; the odd one out fights alone on routes of its own.
            let seats: &[_] = if gd.mode()["type"] == "MULTI" { &[Some(true), Some(false)] } else { &[None] };
            for &paired in seats {
                let field = Field { season, gd: &gd, round, leader: Some(leader), paired };
                let wave = build_boss_wave(&gd, &mut Rng::new(0), &picks, round, leader, paired != Some(true))?;
                field.flights(&wave, &mut flights)?;
                for (list, rows) in [&mut parts, &mut summons].into_iter().zip(field.extras(&wave, &mut flights)?) {
                    if !rows.is_empty() {
                        let list = list.entry(leader).or_insert_with(|| json!([]));
                        list.as_array_mut().expect("a list of rows").extend(rows);
                    }
                }
            }
        }
    }
    let digest = digest(&json!([flights, parts, summons]));
    Ok(json!({"mode": mode, "flights": flights, "parts": parts, "summons": summons, "table_digest": digest}))
}

/// A schedule that draws a flying enemy every round, so that the waves name the routes of all their flying groups.
fn flying_picks(gd: &GameData) -> Result<Value, String> {
    let entry = entries(&gd.factions()["entries"]).map(|(_, e)| e).find(|e| e["fly"] == true).ok_or("no flying enemy")?;
    let pick = json!({"key": entry["key"], "normal": entry["N"][0]["key"], "elite": entry["E"][0]["key"], "fly": true});
    Ok(json!({"picks": vec![pick; 256]}))
}

struct Field<'a> {
    season: &'a Season,
    gd: &'a GameData,
    round: i32,
    leader: Option<&'a str>,
    /// Whether two co-op seats share the leader's field.
    paired: Option<bool>,
}

impl Field<'_> {
    fn tile(&self, (row, col): Tile) -> Value {
        json!([row + if self.leader.is_some() { BOARD_ROWS_ABOVE_BOSS } else { 0 }, col])
    }

    /// One row for each different way to fly, with the groups that take it.
    fn flights(&self, wave: &Wave, rows: &mut Vec<Value>) -> Result<(), String> {
        let first = rows.len();
        let template = self.gd.wave(wave.template_id.as_deref().unwrap_or_default()).ok_or("a round without a wave")?;
        for spawn in wave.spawns.iter().filter(|s| s["preview"]["fly"] == true && s["tag"].is_null()) {
            // The template leaves a slot for each group the round's draw fills; the others come in every game.
            let action = &template["spawns"][spawn["actionIndex"].as_u64().ok_or("a spawn without its action")? as usize];
            let enemy = if action["slot"].is_null() { &spawn["enemyKey"] } else { &Value::Null };
            let group = json!({"time": spawn["time"], "slot": action["slot"], "enemy": enemy});
            let row = self.route(&wave.routes[index(spawn)?], "wave", first, rows)?;
            array_mut(&mut row["groups"]).push(group);
        }
        let bounty = [json!({"card": {"enemyKey": flying_picks(self.gd)?["picks"][0]["key"], "count": 1}})];
        let sides: &[_] = match (self.leader, self.paired) {
            (None, _) => &[None],
            (_, Some(true)) => &[Some("L"), Some("R")],
            _ => &[Some("L")],
        };
        for &side in sides {
            for spawn in bounty_spawns(self.gd, self.round, wave, &bounty, "", side) {
                self.route(&wave.routes[index(&spawn)?], "wave", first, rows)?["bounty"] = json!(true);
            }
        }
        Ok(())
    }

    fn route<'r>(&self, route: &Value, source: &str, first: usize, rows: &'r mut Vec<Value>) -> Result<&'r mut Value, String> {
        let mut stretches = RouteRow::from_record(route).flight()?;
        if self.leader.is_some()
            && let Some(&last) = stretches.last().and_then(|tiles| tiles.last())
            && let Some(more) = self.portal(last)?
        {
            stretches.extend(more);
        }
        let mut jumps = vec![];
        let mut cells: Vec<Value> = vec![];
        for stretch in stretches {
            if !cells.is_empty() {
                jumps.push(cells.len());
            }
            cells.extend(stretch.into_iter().map(|tile| self.tile(tile)));
        }
        let gate = gate_of(&route["start"], Some(self.leader.is_some()));
        let same = |row: &Value| row["source"] == source && row["gate"] == gate && array(&row["cells"]) == cells;
        let at = match rows[first..].iter().position(same) {
            Some(at) => first + at,
            None => {
                rows.push(json!({"round": self.round, "leader": self.leader, "paired": self.paired, "source": source,
                    "gate": gate, "cells": cells, "jumps": jumps, "groups": [], "bounty": false}));
                rows.len() - 1
            }
        };
        Ok(&mut rows[at])
    }

    /// On a leader's field a way that ends on a portal goes on from the farthest exit, straight to the gate nearest to the
    /// portal. Every map has the same marks there.
    fn portal(&self, (row, col): Tile) -> Result<Option<Vec<Vec<Tile>>>, String> {
        let stage = self.gd.mode()["stages"][0].as_str().ok_or("a mode without maps")?;
        let marks = array(self.season.pack.stage_marks(stage));
        // The board is 21 tiles wide.
        let marked = |mark: &str| {
            let tiles = marks[..FIELD_ROWS * 21].iter().enumerate().filter(move |(_, m)| **m == *mark);
            tiles.map(|(i, _)| (i as i32 / 21, i as i32 % 21)).collect::<Vec<Tile>>()
        };
        if !marked("telin").contains(&(row, col)) {
            return Ok(None);
        }
        let far = |&(r, c): &Tile| (r - row).pow(2) + (c - col).pow(2);
        let (exits, gates) = (marked("telout"), marked("end"));
        let (exit, gate) = exits.iter().max_by_key(|t| far(t)).zip(gates.iter().min_by_key(|t| far(t))).ok_or("a portal to nowhere")?;
        let (start, end) = ([exit.0, exit.1], [gate.0, gate.1]);
        RouteRow::from_record(&json!({"motion": "FLY", "start": start, "end": end})).flight().map(Some)
    }

    /// The leader's parts, then the enemies it summons; the ways of the flying ones go to `flights`.
    fn extras(&self, wave: &Wave, flights: &mut Vec<Value>) -> Result<[Vec<Value>; 2], String> {
        let leader = wave.spawns.iter().find(|s| s["tag"] == "boss").ok_or("a leader's wave without the leader")?;
        let (key, start) = (leader["enemyKey"].as_str().unwrap_or_default(), leader["time"].as_f64().unwrap_or(0.));
        let from = |spawn: &Value| tile(&wave.routes[index(spawn)?]["start"]);
        let home = from(leader)?;
        let ability = &self.season.pack.enemies().records()[key]["ability"];
        let own = &wave.overrides[key]["skills"];
        let skills = array(if own.is_array() { own } else { &ability["skills"] });
        let skill = |name: &str| skills.iter().find(|s| s["prefabKey"] == name).unwrap_or(&Value::Null);
        let branches = self.season.pack.boss_branches(wave.template_id.as_deref().unwrap_or_default());
        let branch = |name: &str| &branches.unwrap_or(&Value::Null)[name][0][0];

        let (mut parts, mut summons) = (vec![], vec![]);
        for spawn in &wave.spawns {
            let echo = spawn["enemyKey"] == ECHO;
            if spawn["tag"] == "part" || echo {
                let count = spawn["count"].as_i64().unwrap_or(1);
                let every = (count > 1).then(|| spawn["interval"].clone());
                let row = self.site(&spawn["enemyKey"], Some(from(spawn)?), "start");
                if echo { &mut summons } else { &mut parts }.push(with(row, &spawn["time"], every, Some(count)));
            }
        }
        // A skill's first use and its period; a cast waits for the attack under way, so each may come some seconds later.
        let timer = |skill: &Value| (json!(start + skill["initCooldown"].as_f64().unwrap_or(0.)), Some(skill["cooldown"].clone()));
        match ability["kind"].as_str().unwrap_or_default() {
            "helm" => {
                let drone = branch("boss_summon_enemy");
                let (first, period) = timer(skill("2"));
                let row = self.site(&drone["enemyKey"], Some(tile(&drone["route"]["start"])?), "timer");
                summons.push(with(row, &first, period, None));
                let shown = flights.len();
                self.route(&drone["route"], "summon", shown, flights)?;
            }
            "pipe" => {
                let site = |trigger| Ok::<_, String>(self.site(&json!(ECHO), Some(tile(&branch("summon_enemy")["route"]["start"])?), trigger));
                let period = ability["high"].as_f64().ok_or("the pipe has no period")?;
                summons.push(with(site("timer")?, &json!(start + period), Some(json!(period)), None));
                let mut faster = with(site("leader_hp")?, &Value::Null, Some(ability["low"].clone()), None);
                faster["hp_ratio"] = ability["talent"]["1.hp_ratio"].clone();
                summons.push(faster);
            }
            "mech" => {
                // Two tiles to each side and one up; with armour from the start they come back every so often.
                let again = &skill("SkSummonArmor")["spCost"];
                let half = &ability["talent"]["Armor.hp_ratio"];
                for side in [-2, 2] {
                    let mut row = self.site(&json!(PLATE), Some((home.0 + 1, home.1 + side)), "start");
                    if half.is_null() {
                        row = with(row, &json!(start), Some(again.clone()), None);
                    } else {
                        row["trigger"] = json!("leader_hp");
                        row["hp_ratio"] = half.clone();
                    }
                    parts.push(row);
                }
                summons.push(with(self.site(&skill("SommonSquad")["bbStr"]["enemy_key"], None, "skill"), &Value::Null, None, None));
            }
            "lion" => {
                for piece in ["enemy_10028_vtswd", "enemy_10029_vtshld", "enemy_10030_vtwand"] {
                    summons.push(with(self.site(&json!(piece), None, "skill"), &Value::Null, None, None));
                }
            }
            "spider" => {
                let net = skill("Net");
                let (first, period) = timer(net);
                summons.push(with(self.site(&net["bbStr"]["enemy_key"], None, "timer"), &first, period, None));
            }
            _ => {}
        }
        Ok([parts, summons])
    }

    fn site(&self, enemy: &Value, at: Option<Tile>, trigger: &str) -> Value {
        let cells: Vec<_> = at.into_iter().map(|tile| self.tile(tile)).collect();
        json!({"paired": self.paired, "enemy": enemy, "fixed": at.is_some(), "cells": cells, "trigger": trigger,
            "hp_ratio": null, "time": null, "every": null, "count": 1})
    }
}

fn with(mut row: Value, time: &Value, every: Option<Value>, count: Option<i64>) -> Value {
    row["time"] = json!(time.as_f64());
    row["every"] = json!(every.and_then(|every| every.as_f64()));
    row["count"] = json!(count);
    row
}

fn index(spawn: &Value) -> Result<usize, String> {
    spawn["routeIndex"].as_u64().map(|i| i as usize).ok_or_else(|| "a spawn without a route".into())
}

fn tile(at: &Value) -> Result<Tile, String> {
    match (at[0].as_i64(), at[1].as_i64()) {
        (Some(row), Some(col)) => Ok((row as i32, col as i32)),
        _ => Err(format!("{at} is not a tile")),
    }
}

fn array_mut(value: &mut Value) -> &mut Vec<Value> {
    value.as_array_mut().expect("a list")
}
