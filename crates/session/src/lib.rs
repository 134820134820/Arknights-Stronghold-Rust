//! A match as an outside player sees it: it stops at every decision, shows the
//! acting seat its public view and legal actions, and plays the battles itself.
//!
//! ```no_run
//! use simcore_session::{Action, Season, Session};
//! let season = Season::open("data".as_ref())?;
//! let mut game = Session::reset(&season, "mode_single_20", 1, 1, &[])?;
//! while let Some(decision) = game.decision() {
//!     let action = decision.legal[0].clone();
//!     game.step(decision.id, Action::Menu(action))?;
//! }
//! println!("{}", game.result().unwrap());
//! # Ok::<(), String>(())
//! ```
pub mod random;

use serde_json::{Value, json};
use simcore::pack::Pack;
use simcore_match::{
    decision,
    flow::phases::{self, Boundary, DecisionKind, Flow},
    match_state::{Match, MatchOptions, MatchRng},
    player_state::Seat,
};
pub use simcore_season::Season;
use std::sync::Arc;

/// What the acting seat may see and do. `id` changes after every step.
#[derive(Clone, Debug)]
pub struct Decision {
    pub id: u64,
    pub seat: usize,
    pub kind: DecisionKind,
    pub observation: Value,
    pub legal: Vec<Value>,
}

/// One answer to a decision.
#[derive(Clone, Debug)]
pub enum Action {
    /// An entry of `legal`, or during preparation a single `deploy`, `move`,
    /// `turn`, `withdraw` or `reorder` that the piece's movement mask allows.
    Menu(Value),
    /// The whole target board during preparation: `{"pieces":[…],"summons":[…]}`.
    /// Preparation goes on until `["end"]`.
    Layout(Value),
}

/// One match. `clone` forks it with its random streams.
#[derive(Clone)]
pub struct Session {
    flow: Flow,
    pack: Arc<Pack>,
    decision: Option<Decision>,
    result: Value,
}

impl Session {
    /// Start `mode` with 1–4 seats, or one for a solo mode. `players` holds one
    /// optional account per seat; an empty slice gives everyone a full roster.
    pub fn reset(
        season: &Season,
        mode: &str,
        seed: u32,
        seats: usize,
        players: &[Value],
    ) -> Result<Self, String> {
        Self::start(season, mode, seed, seats, players, None)
    }

    /// Start a co-op match of one seat that stands for the part `team_share` of a co-op team, above 0 and at most 1. The
    /// shared life shown at the start of a leader round and checked for the hidden round is the seat’s pool divided by this share.
    /// The layers that open the hidden round and the lives lost in a leader's overtime are scaled by it. The seat of a
    /// team of two or more meets both leaders of a two-leader level.
    pub fn reset_share(
        season: &Season,
        mode: &str,
        seed: u32,
        players: &[Value],
        team_share: f64,
    ) -> Result<Self, String> {
        Self::start(season, mode, seed, 1, players, Some(team_share))
    }

    fn start(
        season: &Season,
        mode: &str,
        seed: u32,
        seats: usize,
        players: &[Value],
        team_share: Option<f64>,
    ) -> Result<Self, String> {
        let gd = season.modes.get(mode)?;
        if !gd.is_solo() && !mode.starts_with("mode_multi_") {
            return Err(format!("unsupported mode: {mode}"));
        }
        Match::check_seats(&gd, seats)?;
        if !players.is_empty() && players.len() != seats {
            return Err("players must be empty or have one account per seat".into());
        }
        let full = json!({});
        let seats = (0..seats)
            .map(|seat| Seat::from_account(seat, players.get(seat).unwrap_or(&full)))
            .collect::<Result<Vec<_>, _>>()?;
        let mut game = Match::new(gd, MatchOptions { seed }, seats)?;
        if let Some(share) = team_share {
            game.set_team_share(share)?;
        }
        let mut session = Self {
            flow: Flow::new(game)?,
            pack: season.pack.clone(),
            decision: None,
            result: Value::Null,
        };
        session.advance()?;
        Ok(session)
    }

    /// The pending decision, or `None` once the match has ended.
    pub fn decision(&self) -> Option<&Decision> {
        self.decision.as_ref()
    }

    /// Victory, rounds passed and per-seat statistics of a finished match.
    pub fn result(&self) -> Option<&Value> {
        self.decision.is_none().then_some(&self.result)
    }

    pub fn round(&self) -> i32 {
        self.flow.game.state.round
    }

    /// Answer the pending decision and play on to the next one. An error leaves
    /// the match as it was.
    pub fn step(&mut self, id: u64, action: Action) -> Result<(), String> {
        match &self.decision {
            None => return Err("the match has ended".into()),
            Some(now) if now.id != id => {
                return Err(format!("stale decision {id}, expected {}", now.id));
            }
            Some(_) => {}
        }
        // The working copy goes without the answered decision, whose observation is a large tree.
        let now = self.decision.take().expect("checked above");
        let mut next = self.clone();
        match next.apply(&now, action).and_then(|()| next.advance()) {
            Ok(()) => {
                *self = next;
                Ok(())
            }
            Err(error) => {
                self.decision = Some(now);
                Err(error)
            }
        }
    }

    /// Draw differently from here on, for sampling several outcomes of one state. What the match has
    /// already drawn stays, such as this round's enemies and the hidden leader.
    pub fn reseed(&mut self, seed: u32) {
        self.flow.game.state.seed = seed;
        self.flow.game.rng = MatchRng::new(seed);
    }

    /// The state after `reset` or `step`, in the form the `simcore match` protocol sends.
    pub fn view(&self) -> Value {
        match &self.decision {
            Some(d) => json!({"done":false,"round":self.round(),"phase":d.kind.as_str(),
                "id":d.id,"seat":d.seat,"observation":d.observation,"legal":d.legal}),
            None => {
                json!({"done":true,"round":self.round(),"phase":"result","result":self.result})
            }
        }
    }

    fn apply(&mut self, now: &Decision, action: Action) -> Result<(), String> {
        let prep = now.kind == DecisionKind::Prep;
        let game = &self.flow.game;
        let moves = match action {
            Action::Menu(action) if now.legal.contains(&action) => {
                return self.flow.step(now.id, &action);
            }
            Action::Menu(action) if prep => vec![game.plan_move(now.seat, &action)?],
            Action::Menu(_) => return Err("action is not in legal".into()),
            Action::Layout(layout) if prep => game.plan_layout(now.seat, &layout)?,
            Action::Layout(_) => return Err("a layout needs the preparation phase".into()),
        };
        if moves.is_empty() {
            return Err("the board already matches this layout".into());
        }
        for step in moves {
            let Boundary::Decision(phases::Decision { id, .. }) = self.flow.advance()? else {
                return Err("the layout left the preparation phase".into());
            };
            self.flow.step(id, &step.action())?;
        }
        Ok(())
    }

    fn advance(&mut self) -> Result<(), String> {
        loop {
            match self.flow.advance()? {
                Boundary::Battle(_) => {
                    self.flow.fight(&self.pack)?;
                }
                Boundary::Result(result) => {
                    self.result = result.clone();
                    self.decision = None;
                    return Ok(());
                }
                Boundary::Decision(d) => {
                    let mut view = decision::view(&self.flow.game, d.seat, d.kind)?;
                    let Value::Array(legal) = view["legal"].take() else {
                        return Err("decision without legal actions".into());
                    };
                    self.decision = Some(Decision {
                        id: d.id,
                        seat: d.seat,
                        kind: d.kind,
                        observation: view["observation"].take(),
                        legal,
                    });
                    return Ok(());
                }
            }
        }
    }
}

/// Run one standalone battle to its end.
pub fn battle(pack: &Pack, spec: &Value) -> Result<Value, String> {
    let mut battle = simcore::engine::Battle::prepare(spec, pack)?.build()?;
    while battle.result().is_none() {
        battle.step()?;
    }
    let mut result = battle.result().cloned().unwrap_or_default();
    result["frames"] = battle.tick().into();
    Ok(result)
}
