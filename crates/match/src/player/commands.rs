use super::placement::MoveResult;
use crate::match_state::Match;
use serde_json::Value;

impl Match {
    pub fn use_command(&mut self, seat: usize, effect_id: &str, target: &Value) -> MoveResult {
        self.apply_use_command(seat, effect_id, target)
    }

    fn apply_use_command(&mut self, seat: usize, effect_id: &str, target: &Value) -> MoveResult {
        self.execute_command(seat, effect_id, target)
    }

    pub fn pick_command(&mut self, seat: usize, id: &str, idx: usize) -> MoveResult {
        self.apply_pick_command(seat, id, idx)
    }

    fn apply_pick_command(&mut self, seat: usize, id: &str, idx: usize) -> MoveResult {
        self.pick_command_draft(seat, id, idx)
    }
}
