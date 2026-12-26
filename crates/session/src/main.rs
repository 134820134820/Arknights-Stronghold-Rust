use serde::Deserialize;
use serde_json::{Value, json};
use simcore_session::{Action, Season, Session, battle, random};
use std::{
    collections::BTreeMap,
    env,
    io::{self, BufRead, Write},
    path::Path,
    time::Instant,
};

#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const USAGE: &str = "simcore battle --data DIR < spec.json
simcore bench --data DIR [--runs N] < spec.json
simcore bench-match --data DIR [--mode MODE] [--seats 1..4] [--seed N] [--runs N]
simcore match --data DIR
simcore live";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Reset {
        mode: String,
        seed: u32,
        #[serde(default = "one")]
        seats: usize,
        #[serde(default)]
        players: Vec<Value>,
        #[serde(rename = "teamShare")]
        team_share: Option<f64>,
    },
    Observe {
        #[serde(default)]
        session: u64,
    },
    Step {
        #[serde(default)]
        session: u64,
        id: u64,
        action: Option<Value>,
        layout: Option<Value>,
    },
    Clone {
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

fn one() -> usize {
    1
}

struct Server<'a> {
    season: &'a Season,
    sessions: BTreeMap<u64, Session>,
    /// Forks count up from 1; a reset starts over with session 0.
    forks: u64,
}

impl Server<'_> {
    fn answer(&mut self, line: &str) -> Result<Value, String> {
        let handle = match serde_json::from_str(line).map_err(|e| e.to_string())? {
            Request::Reset {
                mode,
                seed,
                seats,
                players,
                team_share,
            } => {
                let game = match team_share {
                    None => Session::reset(self.season, &mode, seed, seats, &players)?,
                    Some(share) if seats == 1 => {
                        Session::reset_share(self.season, &mode, seed, &players, share)?
                    }
                    Some(_) => return Err("teamShare needs a co-op match of one seat".into()),
                };
                self.sessions = BTreeMap::from([(0, game)]);
                self.forks = 0;
                0
            }
            Request::Observe { session } => session,
            Request::Step {
                session,
                id,
                action,
                layout,
            } => {
                let action = match (action, layout) {
                    (Some(action), None) => Action::Menu(action),
                    (None, Some(layout)) => Action::Layout(layout),
                    _ => return Err("give either action or layout".into()),
                };
                let game = self.sessions.get_mut(&session).ok_or("unknown session")?;
                game.step(id, action)?;
                session
            }
            Request::Clone { session, seed } => {
                let mut fork = self
                    .sessions
                    .get(&session)
                    .ok_or("unknown session")?
                    .clone();
                if let Some(seed) = seed {
                    fork.reseed(seed);
                }
                self.forks += 1;
                self.sessions.insert(self.forks, fork);
                self.forks
            }
            Request::Drop { session: 0 } => return Err("session 0 is the match itself".into()),
            Request::Drop { session } => {
                self.sessions.remove(&session).ok_or("unknown session")?;
                return Ok(json!({"dropped":session}));
            }
            Request::Battle { spec } => return battle(&self.season.pack, &spec),
        };
        let mut view = self.sessions.get(&handle).ok_or("unknown session")?.view();
        view["session"] = handle.into();
        Ok(view)
    }
}

/// Play matches. This and `follow` read one JSON request per line and write one JSON reply per line.
fn serve(season: &Season) -> Result<(), String> {
    let mut server = Server {
        season,
        sessions: BTreeMap::new(),
        forks: 0,
    };
    answer(|line| {
        server
            .answer(line)
            .unwrap_or_else(|error| json!({"error":error}))
    })
}

fn answer(mut reply: impl FnMut(&str) -> Value) -> Result<(), String> {
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        writeln!(out, "{}", reply(&line))
            .and_then(|()| out.flush())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Follow a match played elsewhere: the requests and replies of the C library, one per line.
fn follow() -> Result<(), String> {
    let mut port = simcore_live::Port::default();
    answer(|line| port.reply(line.as_bytes()))
}

fn bench(season: &Season, spec: &Value, runs: u32) -> Result<Value, String> {
    let start = Instant::now();
    let mut frames = 0;
    for _ in 0..runs {
        frames += battle(&season.pack, spec)?["frames"].as_u64().unwrap_or(0);
    }
    let seconds = start.elapsed().as_secs_f64();
    Ok(
        json!({"runs":runs,"frames":frames,"seconds":seconds,"framesPerSecond":frames as f64 / seconds}),
    )
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let command = args.next().ok_or(USAGE)?;
    if env::args()
        .skip(1)
        .any(|arg| arg == "--help" || arg == "-h")
    {
        println!("{USAGE}");
        return Ok(());
    }
    let mut options = BTreeMap::new();
    while let Some(flag) = args.next() {
        let name = flag.strip_prefix("--").ok_or(USAGE)?.to_owned();
        options.insert(name, args.next().ok_or(USAGE)?);
    }
    if command == "live" && options.is_empty() {
        return follow();
    }
    let data = options.remove("data").ok_or(USAGE)?;
    let mode = options.remove("mode");
    let mut number = |name: &str| match options.remove(name) {
        Some(text) => text.parse::<u32>().map_err(|e| format!("--{name}: {e}")),
        None => Ok(1),
    };
    let (runs, seed, seats) = (number("runs")?, number("seed")?, number("seats")?);
    if runs == 0 {
        return Err("--runs must be at least 1".into());
    }
    if let Some(name) = options.keys().next() {
        return Err(format!("unknown option --{name}\n{USAGE}"));
    }
    let spec = || {
        let text = io::read_to_string(io::stdin()).map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    };
    let open = || Season::open(Path::new(&data));
    let output = match command.as_str() {
        "match" => return serve(&open()?),
        "battle" => battle(&open()?.pack, &spec()?)?,
        "bench" => bench(&open()?, &spec()?, runs)?,
        "bench-match" => {
            let mode = mode.as_deref().unwrap_or("mode_single_20");
            random::bench(&open()?, mode, seats as usize, seed, runs)?
        }
        _ => return Err(USAGE.into()),
    };
    println!("{output}");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
