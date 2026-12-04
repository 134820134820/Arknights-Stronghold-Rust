use super::phases::{DecisionKind, Flow, FlowEvent};
use crate::match_state::Phase;
use serde_json::{Value, json};

impl Flow {
    pub(crate) fn enter_prep(&mut self) {
        self.game.state.phase = Phase::Prep;
        self.game.state.sp = Value::Null;
        let round = self.game.state.round;
        let alive = self.alive_seats();
        for &seat in &alive {
            self.game.players[seat].ready = false;
            self.game.begin_command_prep(seat);
            self.game.check_item_merges(seat, true);
            self.game.recompute_player(seat);
            self.game
                .emit_effect(seat, "onPrepStart", json!({"round":round}));
            self.game.recompute_player(seat);
        }
        let secs = if self.game.solo_untimed() {
            None
        } else {
            self.game.gd.prep_time(round)
        };
        self.game.set_deadline(secs, false);
        for seat in alive {
            self.queue(0, FlowEvent::PrepTurn { seat, round });
        }
    }

    pub(crate) fn prep_turn(&mut self, seat: usize, round: i32) {
        let ps = &self.game.players[seat];
        if self.game.state.phase == Phase::Prep
            && self.game.state.round == round
            && ps.alive
            && !ps.ready
        {
            self.request(seat, DecisionKind::Prep);
        }
    }

    pub(crate) fn end_prep(&mut self) -> Result<(), String> {
        if self.game.state.phase != Phase::Prep {
            return Ok(());
        }
        self.apply_prep_end();
        let round = self.game.state.round;
        if round == self.game.gd.boss_round() {
            self.start_final_assault(false)
        } else if Some(round) == self.game.gd.hidden_round() {
            self.start_final_assault(true)
        } else {
            self.start_combat()
        }
    }

    pub(crate) fn apply_prep_end(&mut self) {
        self.game.set_deadline(None, false);
        let round = self.game.state.round;
        let alive = self.alive_seats();
        for &seat in &alive {
            self.game
                .emit_effect(seat, "onPrepEnd", json!({"round":round}));
        }
        for &seat in &alive {
            self.game.end_player_prep(seat);
        }
        if round == self.game.gd.boss_round() {
            self.game.state.hidden_layer_sum = alive
                .iter()
                .map(|&seat| self.game.activated_layers(seat))
                .sum();
        }
    }
}
