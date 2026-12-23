// Choice validation and application live in choices.rs.
use super::phases::{DecisionKind, Flow};
use crate::{array, choices::generate_draft, match_state::Phase};
use serde_json::json;

impl Flow {
    pub(crate) fn enter_sp_draft(&mut self) {
        let m = &self.game;
        let mut rng = m.rng.draft;
        let draft = generate_draft(
            &m.gd,
            &mut rng,
            m.state.round,
            m.state.stage_id.as_deref(),
            |bond| m.bond_playable(bond),
            |id| m.can_gain_item(id),
        );
        self.game.rng.draft = rng;
        let alive = self.alive_seats();
        let Some(mut draft) = draft.filter(|_| !alive.is_empty()) else {
            self.enter_prep();
            return;
        };
        draft.as_object_mut().unwrap().extend(
            json!({
                "order":self.draw_order(&alive),"idx":0,"picks":{},"taken":{}
            })
            .as_object()
            .unwrap()
            .clone(),
        );
        self.game.state.phase = Phase::SpDraft;
        self.game.state.sp = draft;
        self.game.start_sp_turn();
        self.request_card();
    }

    fn sp_turn(&self) -> Option<usize> {
        let s = &self.game.state.sp;
        self.player_index(s["order"][s["idx"].as_u64()? as usize].as_str()?)
    }

    pub(crate) fn request_card(&mut self) {
        if let Some(seat) = self.sp_turn()
            && array(&self.game.state.sp["cards"])
                .iter()
                .any(|card| self.game.sp_card_available(card))
        {
            self.request(seat, DecisionKind::Card);
        } else {
            self.enter_prep();
        }
    }
}
