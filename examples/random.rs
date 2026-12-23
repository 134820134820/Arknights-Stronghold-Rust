//! Play one match with a random policy:
//! `cargo run --release --example random -- ./data mode_multi_normal 4`
use simcore_session::{
    Action, Season, Session,
    random::{self, Rng},
};
use std::{env, path::Path};

fn main() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [data, mode, seats] = args.as_slice() else {
        return Err("usage: random DATA MODE SEATS".into());
    };
    let seats = seats.parse().map_err(|_| "SEATS must be 1..4")?;
    let season = Season::open(Path::new(data))?;
    let mut game = Session::reset(&season, mode, 1, seats, &[])?;

    let mut rng = Rng::new(1);
    while let Some(decision) = game.decision() {
        // `legal` leaves out board moves. `choose` reads the deployments from `observation.self.moves`.
        let action = random::choose(decision, &mut rng)?;
        println!("round {} seat {}: {action}", game.round(), decision.seat);
        game.step(decision.id, Action::Menu(action))?;
    }
    println!("{}", game.result().unwrap());
    Ok(())
}
