//! A policy that knows nothing: pick a kind of action, then one action of that kind.
use crate::{Action, Decision, Season, Session};
use serde_json::{Value, json};
pub use simcore_model::rng::Rng;
use std::{collections::BTreeMap, time::Instant};

/// Every way to deploy a piece from the hand, read from the compact move masks.
fn deployments(observation: &Value) -> Vec<Value> {
    let me = &observation["self"];
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let hand = list(&me["hand"]);
    let (tiles, directions) = (list(&me["deployMap"]), list(&me["directions"]));
    let mut out = vec![];
    for piece in list(&me["moves"]) {
        if !hand.iter().any(|p| p["uid"] == piece["uid"]) {
            continue;
        }
        for (tile, mask) in tiles.iter().zip(list(&piece["mask"])) {
            for (bit, direction) in directions.iter().enumerate() {
                if mask.as_u64().unwrap_or(0) >> bit & 1 == 1 {
                    out.push(json!([
                        "deploy",
                        piece["uid"],
                        tile["row"],
                        tile["col"],
                        direction
                    ]));
                }
            }
        }
    }
    out
}

/// One answer to `decision`.
pub fn choose(decision: &Decision, rng: &mut Rng) -> Result<Value, String> {
    let deployments = deployments(&decision.observation);
    let mut kinds = BTreeMap::<&str, Vec<&Value>>::new();
    for action in decision.legal.iter().chain(&deployments) {
        let kind = action[0].as_str().ok_or("unnamed action")?;
        kinds.entry(kind).or_default().push(action);
    }
    let mut pick = |n: usize| (rng.draw() * n as f64) as usize;
    let actions = kinds.values().nth(pick(kinds.len())).ok_or("no action")?;
    Ok(actions[pick(actions.len())].clone())
}

/// Play to the end and count the decisions.
pub fn play(game: &mut Session, rng: &mut Rng) -> Result<u64, String> {
    let mut steps = 0;
    while let Some(decision) = game.decision() {
        let action = choose(decision, rng)?;
        game.step(decision.id, Action::Menu(action))?;
        steps += 1;
    }
    Ok(steps)
}

/// Play `games` matches from consecutive seeds and time them.
pub fn bench(
    season: &Season,
    mode: &str,
    seats: usize,
    seed: u32,
    games: u32,
) -> Result<Value, String> {
    let start = Instant::now();
    let (mut wins, mut rounds, mut steps) = (0u64, 0u64, 0u64);
    for seed in (0..games).map(|i| seed.wrapping_add(i)) {
        let mut game = Session::reset(season, mode, seed, seats, &[])?;
        steps += play(&mut game, &mut Rng::new(seed))?;
        let result = game.result().ok_or("unfinished match")?;
        wins += u64::from(result["victory"] == true);
        rounds += result["roundsPassed"].as_u64().ok_or("missing rounds")?;
    }
    let seconds = start.elapsed().as_secs_f64();
    Ok(
        json!({"mode":mode,"seats":seats,"games":games,"wins":wins,"rounds":rounds,"steps":steps,
        "seconds":seconds,"stepsPerSecond":steps as f64 / seconds}),
    )
}
