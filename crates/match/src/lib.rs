pub mod band_command_effects;
pub mod band_commands;
pub mod band_progress;
pub mod board;
pub mod bonds_meta;
pub mod builtin_meta;
pub mod choices;
pub mod dsl_meta;
mod ducklord;
pub mod effects_meta;
pub mod fields;
pub mod final_assault;
mod interface;
pub mod session;
pub mod flow {
    pub mod boss_rounds;
    pub mod combat;
    pub mod common;
    pub mod infra;
    pub mod phases;
    mod prep;
    pub mod settle;
    mod sp_draft;
    pub mod unite_phase;
}
pub use simcore_season::gamedata;
pub mod item_progress;
pub mod match_state;
pub mod operator_traits;
pub mod player_state;
pub mod preview;
pub mod player {
    pub mod acquire;
    pub mod basics;
    pub mod commands;
    pub mod common;
    pub mod diy;
    pub mod economy;
    pub mod items;
    pub mod pieces;
    pub mod placement;
    pub mod prep;
    pub mod round;
}
pub mod pool;
pub mod results;
pub mod scheduler;

pub mod unite;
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

pub mod random;
