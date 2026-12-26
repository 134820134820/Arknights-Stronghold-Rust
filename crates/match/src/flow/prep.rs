//! A preparation phase asks each living seat for as many actions as needed.
//! Moves are ordinary actions before "end". Virtual time cannot time out a player.
use super::phases::{DecisionKind, Flow, FlowEvent};
use crate::{match_state::Phase, player_state::PlayerState};
use serde_json::{Value, json};

impl crate::match_state::Match {
    /// The seat as an effect sees it when its outcome depends on who stands on the board
    /// or which bonds that activates. Every such effect looks through here, so the count
    /// tells a player when a lineup held in the middle of a preparation has had its use.
    /// Neither end of a preparation counts.
    pub(crate) fn lineup(&mut self, seat: usize) -> &PlayerState {
        if self.state.is_prep() && self.effect_dispatch.prep_end.is_empty() {
            self.players[seat].lineup_reads += 1;
        }
        &self.players[seat]
    }

    pub fn start_preparation(&mut self, seat: usize) {
        let round = self.state.round;
        self.players[seat].ready = false;
        self.begin_command_prep(seat);
        self.check_item_merges(seat, true);
        self.recompute_player(seat);
        self.emit_effect(seat, "onPrepStart", json!({"round":round}));
        self.recompute_player(seat);
        self.players[seat].lineup_reads = 0;
    }
}

impl Flow {
    pub(crate) fn enter_prep(&mut self) {
        self.game.state.phase = Phase::Prep;
        self.game.state.sp = Value::Null;
        let round = self.game.state.round;
        let alive = self.alive_seats();
        for &seat in &alive {
            self.game.start_preparation(seat);
        }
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

    pub(crate) fn finish_prep(&mut self) -> Result<(), String> {
        self.apply_prep_end();
        self.launch_prepared_round()
    }

    pub(crate) fn apply_prep_end(&mut self) {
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

    pub(crate) fn launch_prepared_round(&mut self) -> Result<(), String> {
        let round = self.game.state.round;
        if round == self.game.gd.boss_round() {
            self.start_final_assault(false)
        } else if Some(round) == self.game.gd.hidden_round() {
            self.start_final_assault(true)
        } else {
            self.start_combat()
        }
    }
}
