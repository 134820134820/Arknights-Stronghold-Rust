use serde_json::{Value, json};
use simcore_match::session::Session;
use simcore_model::rng::Rng;
use simcore_season::Season;
use std::{collections::BTreeMap, time::Instant};

pub fn run(season: &Season, seats: u32, seed: u32, games: u32, tier: u32) -> Result<Value, String> {
    if games == 0 || seed.checked_add(games - 1).is_none() {
        return Err("invalid game count or seed".into());
    }
    let start = Instant::now();
    let (mut wins, mut rounds, mut steps) = (0u64, 0u64, 0u64);
    for i in 0..games {
        let mut game = Session::reset(season, seed + i, tier as usize, seats as usize, &[])?;
        let mut rng = Rng::new(seed + i);
        while let Some(d) = game.decision() {
            let mut groups = BTreeMap::<&str, Vec<&Value>>::new();
            for action in game.legal_actions() {
                groups
                    .entry(action[0].as_str().unwrap())
                    .or_default()
                    .push(action);
            }
            if groups.is_empty() {
                return Err("no legal action".into());
            }
            let group = groups
                .values()
                .nth((rng.draw() * groups.len() as f64) as usize)
                .unwrap();
            let action = group[(rng.draw() * group.len() as f64) as usize].clone();
            game.step(d.id, &action)?;
            steps += 1;
        }
        let result = game.result().ok_or("missing result")?;
        wins += u64::from(result["victory"] == true);
        rounds += result["roundsPassed"].as_u64().ok_or("missing rounds")?;
    }
    let seconds = start.elapsed().as_secs_f64();
    Ok(
        json!({"seats":seats,"games":games,"wins":wins,"rounds":rounds,"steps":steps,"seconds":seconds,"stepsPerSecond":steps as f64/seconds}),
    )
}
