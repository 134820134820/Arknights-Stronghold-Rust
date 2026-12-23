//! Match rules of 卫戍协议.
//!
//! - Build a [match_state::Match] from a season mode's GameData, [match_state::MatchOptions] and one
//!   [player_state::Seat] per seat, and hand it to [flow::phases::Flow].
//! - [flow::phases::Flow::advance] stops at every [flow::phases::Boundary::Decision]. Give the seat only
//!   the observation and legal actions returned by [decision::view], then call [flow::phases::Flow::step]
//!   with that decision's ID and the action. Waiting never picks a card automatically. In preparation
//!   seats act one by one. An explicit end may give up rewards that lapse this round, but personal cards
//!   and command choices must be resolved first.
//! - [match_state::Match::plan_move] checks one deployment, withdrawal, swap or turn by the same rules as
//!   the movement masks in the observation.
//! - [match_state::Match::plan_layout] validates a complete board, summons included, on a copy and returns
//!   replayable [player::layout_moves::MoveStep]s. Use the latest decision ID for each step; preparation
//!   must still be ended explicitly afterwards.
//! - At Battle call [flow::phases::Flow::fight] with the pack of the same season; at Result read the
//!   settlement. To try a whole batch first, clone the entire Flow, which keeps the decision ID, events
//!   and random streams.
//!
//! To change a rule, start from the matching action in player/, the trigger order in [effects_meta] or the
//! phase changes in flow/, and check actions and visibility in [decision] as well.
//! Run the tests with cargo test -p simcore-match. Tests that need season data run with SIMCORE_DATA set
//! to the season root and -- --ignored appended.

mod band_command_effects;
pub mod band_commands;
pub mod board;
pub mod bonds_meta;
mod builtin_meta;
mod choices;
pub mod decision;
mod ducklord;
pub mod effects_meta;
pub mod fields;
mod final_assault;
pub mod flow {
    pub mod boss_rounds;
    mod combat;
    pub(crate) mod common;
    pub(crate) mod infra;
    pub mod phases;
    mod prep;
    pub(crate) mod settle;
    mod sp_draft;
    mod unite_phase;
}
pub use simcore_season::gamedata;
mod battle_input;
pub mod match_state;
pub mod player_state;
pub mod player {
    pub(crate) mod acquire;
    pub(crate) mod basics;
    pub(crate) mod commands;
    pub(crate) mod common;
    pub mod diy;
    pub(crate) mod economy;
    pub(crate) mod items;
    pub mod layout_moves;
    pub(crate) mod movement;
    pub mod pieces;
    pub mod placement;
    pub(crate) mod prep;
    pub(crate) mod round;
}
pub mod pool;
mod results;
#[cfg(test)]
mod rule_tests;
mod unite;
pub mod waves;

use simcore_model::rng::Rng;

use simcore_season::{array, entries, int, num, positive_int};

use simcore_model::json::{js_number as number, js_truthy as truthy};

fn pick<'a, T>(rng: &mut Rng, list: &'a [T]) -> Option<&'a T> {
    (!list.is_empty()).then(|| &list[(rng.draw() * list.len() as f64) as usize])
}

fn shuffle<T>(rng: &mut Rng, list: &mut [T]) {
    for i in (1..list.len()).rev() {
        list.swap(i, (rng.draw() * (i + 1) as f64) as usize);
    }
}

fn map_piece(ps: &player_state::PlayerState, uid: u64) -> Option<&player_state::Piece> {
    ps.piece_at(ps.find(uid)?)
}
