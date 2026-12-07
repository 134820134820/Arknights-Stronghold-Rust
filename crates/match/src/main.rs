use simcore_match::random;

use serde::Deserialize;
use serde_json::{Value, json};
use simcore_match::session::{Session, battle, load};
use simcore_season::Season;
use std::{
    collections::BTreeMap,
    env,
    io::{self, BufRead, Write},
    path::Path,
    time::Instant,
};

const USAGE: &str = "simcore <match|battle|bench> --data DIR [--runs N (bench only)]\nsimcore bench-match --data DIR [--runs N] [--seed N] [--seats 1..4] [--tier 1..4]";

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Reset {
        #[serde(default = "yes", rename = "includeLegal")]
        include_legal: bool,
        seed: u32,
        tier: Option<usize>,
        mode: Option<String>,
        seats: usize,
        #[serde(default)]
        profiles: Vec<Value>,
    },
    Observe {
        #[serde(default = "yes", rename = "includeLegal")]
        include_legal: bool,
        #[serde(default)]
        session: u64,
    },
    Step {
        #[serde(default = "yes", rename = "includeLegal")]
        include_legal: bool,
        #[serde(default)]
        session: u64,
        id: u64,
        action: Value,
    },
    Clone {
        #[serde(default = "yes", rename = "includeLegal")]
        include_legal: bool,
        #[serde(default)]
        session: u64,
        seed: Option<u32>,
    },
    Drop {
        session: u64,
    },
    Battle {
        spec: Value,
    },
}

fn serve(season: &Season) -> Result<(), String> {
    let mut sessions = BTreeMap::<u64, Session>::new();
    let mut next: u64 = 1;
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let reply = (|| -> Result<Value, String> {
            let request: Request = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            let (handle, include_legal) = match request {
                Request::Reset {
                    include_legal,
                    seed,
                    tier,
                    mode,
                    seats,
                    profiles,
                } => {
                    let root = match (mode, tier) {
                        (Some(mode), None) => {
                            Session::reset_mode(season, seed, &mode, seats, &profiles)?
                        }
                        (None, Some(tier)) => Session::reset(season, seed, tier, seats, &profiles)?,
                        _ => return Err("choose either tier or mode".into()),
                    };
                    sessions.clear();
                    sessions.insert(0, root);
                    (0, include_legal)
                }
                Request::Observe {
                    session,
                    include_legal,
                } => (session, include_legal),
                Request::Step {
                    include_legal,
                    session,
                    id,
                    action,
                } => {
                    sessions
                        .get_mut(&session)
                        .ok_or("unknown session")?
                        .step(id, &action)?;
                    (session, include_legal)
                }
                Request::Clone {
                    session,
                    seed,
                    include_legal,
                } => {
                    let fork = sessions
                        .get(&session)
                        .ok_or("unknown session")?
                        .clone_for_trial(seed);
                    let id = next;
                    next = next.checked_add(1).ok_or("session handles exhausted")?;
                    sessions.insert(id, fork);
                    (id, include_legal)
                }
                Request::Drop { session } => {
                    sessions.remove(&session).ok_or("unknown session")?;
                    return Ok(json!({"dropped":session}));
                }
                Request::Battle { spec } => return battle(&season.pack, &spec),
            };
            let mut view = sessions
                .get(&handle)
                .ok_or("unknown session")?
                .observe_with_legal(include_legal);
            view["session"] = json!(handle);
            Ok(view)
        })()
        .unwrap_or_else(|error| json!({"error":error}));
        serde_json::to_writer(&mut out, &reply).map_err(|e| e.to_string())?;
        writeln!(out)
            .and_then(|_| out.flush())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let command = args.next().ok_or(USAGE)?;
    if command == "--help" || command == "-h" {
        println!("{USAGE}");
        return Ok(());
    }
    if !matches!(
        command.as_str(),
        "match" | "battle" | "bench" | "bench-match"
    ) || args.next().as_deref() != Some("--data")
    {
        return Err(USAGE.into());
    }
    let path = args.next().ok_or(USAGE)?;
    let (mut runs, mut seed, mut seats, mut tier) = (1, 1, 1, 2);
    while let Some(flag) = args.next() {
        let n = args
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or(USAGE)?;
        match (command.as_str(), flag.as_str()) {
            ("bench" | "bench-match", "--runs") if n > 0 => runs = n,
            ("bench-match", "--seed") => seed = n,
            ("bench-match", "--seats") if (1..=4).contains(&n) => seats = n,
            ("bench-match", "--tier") if (1..=4).contains(&n) => tier = n,
            _ => return Err(USAGE.into()),
        }
    }
    let season = load(Path::new(&path))?;
    simcore_match::player::basics::load_box_profile_from_env(Some(Path::new(&path)))?;
    if command == "bench-match" {
        println!("{}", random::run(&season, seats, seed, runs, tier)?);
        return Ok(());
    }
    if command == "match" {
        return serve(&season);
    }
    let spec: Value = serde_json::from_reader(io::stdin().lock()).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut frames = 0;
    let mut wins = 0;
    for _ in 0..runs {
        let result = battle(&season.pack, &spec)?;
        if command == "battle" {
            println!("{result}");
            return Ok(());
        }
        frames += result["frames"].as_u64().ok_or("missing frame count")?;
        wins += u64::from(result["victory"] == true);
    }
    let seconds = start.elapsed().as_secs_f64();
    println!(
        "{}",
        json!({"runs":runs,"wins":wins,"frames":frames,"seconds":seconds,"framesPerSecond":frames as f64/seconds})
    );
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{}", json!({"error":error}));
        std::process::exit(1);
    }
}
