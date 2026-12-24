use super::placement::MoveResult;
use crate::match_state::Match;

impl Match {
    pub fn pick_command(&mut self, seat: usize, id: &str, idx: usize) -> MoveResult {
        self.pick_command_draft(seat, id, idx)
    }
}
