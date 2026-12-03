#[path = "support/random.rs"]
mod random;

use simcore_match::session::load;
use std::{env, path::Path};
fn main() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let data = args
        .first()
        .ok_or("random DATA SEATS [SEED [GAMES [TIER]]]")?;
    let number = |i: usize, default| {
        args.get(i)
            .map_or(Ok(default), |s| s.parse::<u32>().map_err(|e| e.to_string()))
    };
    let (seats, seed, games, tier) = (number(1, 1)?, number(2, 1)?, number(3, 1)?, number(4, 2)?);
    if args.len() > 5 {
        return Err("invalid arguments".into());
    }
    let season = load(Path::new(data))?;
    println!("{}", random::run(&season, seats, seed, games, tier)?);
    Ok(())
}
