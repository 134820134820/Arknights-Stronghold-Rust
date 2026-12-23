use super::placement::MoveResult;
use crate::match_state::Match;
use serde_json::Value;

impl Match {
    pub fn use_command(&mut self, seat: usize, effect_id: &str, target: &Value) -> MoveResult {
        self.reward_page(seat)?;
        self.execute_command(seat, effect_id, target)
    }

    pub fn pick_command(&mut self, seat: usize, id: &str, idx: usize) -> MoveResult {
        self.pick_command_draft(seat, id, idx)
    }
}
