use super::pieces::grant_fielded_tokens;
use crate::{
    array,
    battle_input::player_battle_input,
    bonds_meta::{activated_layers, bond_snapshot, bonds_with_gains, piece_bonds, refresh_bonds},
    flow::infra::EffectEvent,
    gamedata::GameData,
    match_state::{Match, MatchState},
    player_state::{PieceKind, PlayerState},
};
use serde_json::{Value, json};
use simcore_model::unit_content::DECK_TALENTS;
use std::collections::BTreeMap;

impl Match {
    pub fn start_player_round(&mut self, seat: usize, round: i32) {
        let ps = &mut self.players[seat];
        ps.round = ["refreshes", "buys", "sells", "spent", "gainedChess"]
            .into_iter()
            .map(|k| (k.into(), json!(0)))
            .collect();
        ps.pending_layer_gains = None;
        ps.pending_temp_layers = None;
        if round > 1 {
            ps.shop.upgrade_price = json!((crate::number(&ps.shop.upgrade_price) - 1.).max(0.));
        }
        let pending = std::mem::take(&mut ps.pending_funds);
        let ev = self.emit_effect(
            seat,
            "onIncome",
            json!({"round":round,"income":self.gd.income(round),"pending":pending}),
        );
        let nonneg = |n: &Value| n.as_f64().unwrap_or(0.).trunc().max(0.);
        let ps = &mut self.players[seat];
        ps.add_funds(nonneg(&ev["income"]) + nonneg(&ev["pending"]));
        ps.ready = false;
        grant_fielded_tokens(&self.gd, &mut self.state, ps);
        self.roll_shop(seat, true);
        // A frozen shop keeps its goods, so it is not a refresh.
        if !self.players[seat].shop.frozen {
            crate::builtin_meta::settle_mira_goods(self, seat);
        }
        let ps = &mut self.players[seat];
        ps.shop.frozen = false;
        for slot in ps.shop.slots.iter_mut().filter(|s| !s.is_null()) {
            slot["frozen"] = json!(false);
        }
        self.recompute_player(seat);
    }

    pub fn end_player_prep(&mut self, seat: usize) {
        self.resolve_temp(seat);
        let ps = &mut self.players[seat];
        // Rewards due at this prep lapse unpicked (push_offer, mark_promotion_offer); a multi-pick one as a whole.
        let ended = ps.preps_ended;
        ps.offers
            .retain(|o| o["due"].as_i64().is_none_or(|due| due > i64::from(ended)));
        ps.preps_ended += 1;
        ps.temp_due
            .retain(|(uid, _)| ps.temp.iter().flatten().any(|p| p.uid == *uid));
        self.clear_unfrozen_shop(seat);
        if !self.keeps_funds(seat) {
            self.players[seat].funds = 0.;
        }
        self.players[seat].ready = true;
    }

    pub fn eliminate_player(&mut self, seat: usize, round: i32) {
        let ps = &mut self.players[seat];
        ps.alive = false;
        ps.ready = false;
        ps.eliminated_round = Some(round);
        let pieces: Vec<_> = std::mem::take(&mut ps.board)
            .into_iter()
            .map(|(_, p)| p)
            .chain(
                ps.hand
                    .iter_mut()
                    .chain(&mut ps.temp)
                    .filter_map(Option::take),
            )
            .collect();
        for mut p in pieces {
            self.players[seat].return_copies(&self.gd, &mut self.pool, &mut p);
        }
        let ps = &mut self.players[seat];
        ps.temp_due.clear();
        ps.offers.clear();
        ps.personal_choice = Value::Null;
        ps.bounties.clear();
        ps.shop.slots.clear();
        ps.funds = 0.;
        ps.pending_funds = 0.;
        self.recompute_player(seat);
    }

    pub fn recompute_player(&mut self, seat: usize) {
        let mut events = Vec::new();
        let ps = &mut self.players[seat];
        ps.recompute(&self.gd, &self.state, &mut events);
        if self.state.is_prep() {
            grant_fielded_tokens(&self.gd, &mut self.state, ps);
        }
        self.sync_command(seat);
        self.dispatch_queued(seat, events);
    }

    pub fn activated_layers(&self, seat: usize) -> f64 {
        activated_layers(&self.players[seat].bonds)
    }

    pub fn bonds_view(&self, seat: usize) -> crate::bonds_meta::BondStates {
        let ps = &self.players[seat];
        ps.pending_layer_gains.as_ref().map_or_else(
            || ps.bonds.clone(),
            |gains| bonds_with_gains(&ps.bonds, gains),
        )
    }

    pub fn battle_input(
        &mut self,
        seat: usize,
        side: &str,
        col_offset: i32,
        carry: &BTreeMap<u64, Value>,
        reached: bool,
    ) -> Value {
        if self.battle_input_needs_recompute(seat) {
            self.recompute_player(seat);
        }
        self.current_battle_input(seat, side, col_offset, carry, reached)
    }

    pub(crate) fn battle_input_needs_recompute(&self, seat: usize) -> bool {
        let ps = &self.players[seat];
        ps.legality_stale
            || ps
                .deploy_field
                .as_deref()
                .is_some_and(|field| field != self.state.deploy_field_of(ps))
    }

    pub(crate) fn current_battle_input(
        &self,
        seat: usize,
        side: &str,
        col_offset: i32,
        carry: &BTreeMap<u64, Value>,
        reached: bool,
    ) -> Value {
        let mut input = player_battle_input(self, &self.players[seat]);
        input["side"] = json!(side);
        input["colOffset"] = json!(col_offset);
        if reached {
            input["bonds"] = bond_snapshot(&self.bonds_view(seat));
            // The support battle starts with the player's fixed and
            // temporary layers from their own battle. Layer counts
            // stay fixed throughout support.
            for (id, n) in self.players[seat].pending_temp_layers.iter().flatten() {
                if input["bonds"][id]["active"] == true && *n > 0. {
                    input["bonds"][id]["tempLayers"] = json!(n);
                }
            }
        }
        let units = input["units"].as_array_mut().unwrap();
        for u in units.iter_mut() {
            if let Some(value) = u["uid"].as_u64().and_then(|uid| carry.get(&uid)) {
                u["carryState"] = value.clone();
            }
        }
        let extra = self.command_battle_input(seat, units);
        input.as_object_mut().unwrap().extend(extra);
        if self.board_needs_bench(seat)
            || self.hand_has_deck_talent(seat)
            || self.deck_has_shu(seat)
            || self.bonds_need_bench(&input)
            || self.marks_need_bench(&input)
        {
            input["bench"] = json!(self.regulation_bench(seat));
        }
        input
    }

    /// A deck talent works from the hand too.
    fn hand_has_deck_talent(&self, seat: usize) -> bool {
        let ps = &self.players[seat];
        ps.hand
            .iter()
            .flatten()
            .filter(|p| p.kind == PieceKind::Chess)
            .filter_map(|p| ps.chess(&self.gd, &p.id)?["charId"].as_str())
            .any(|id| DECK_TALENTS.contains(&id))
    }

    /// Shu counts the Sui of the whole deck, from the board or from the hand.
    fn deck_has_shu(&self, seat: usize) -> bool {
        let ps = &self.players[seat];
        ps.board
            .iter()
            .map(|(_, p)| p)
            .chain(ps.hand.iter().flatten())
            .filter(|p| p.kind == PieceKind::Chess)
            .filter_map(|p| ps.chess(&self.gd, &p.id)?["charId"].as_str())
            .any(|id| id == "char_2025_shu")
    }

    fn board_needs_bench(&self, seat: usize) -> bool {
        let ps = &self.players[seat];
        ps.board
            .iter()
            .filter(|(_, p)| p.kind == PieceKind::Chess)
            .filter_map(|(_, p)| ps.chess(&self.gd, &p.id))
            .flat_map(|r| array(&r["garrisonIds"]))
            .filter_map(|id| self.gd.garrison(id.as_str()?))
            .any(|r| {
                matches!(
                    r["effectKey"].as_str(),
                    Some(
                        "act3autochess_gar_effect_switchcharinhand[trigger]"
                            | "act3autochess_gar_effect_switchhand_triggergar"
                    )
                )
            })
    }

    fn marks_need_bench(&self, input: &Value) -> bool {
        array(&input["commandMarks"])
            .iter()
            .filter_map(|mark| self.gd.effect(mark["tag"].as_str()?))
            .flat_map(|effect| array(&effect["buffs"]))
            .any(|buff| buff["bbStr"]["key"] == "act3autochess_band22_buff")
    }

    /// A six-member Kazimierz or second-direction Egir effect replaces a fallen member with a hand piece.
    fn bonds_need_bench(&self, input: &Value) -> bool {
        input["bonds"]
            .as_object()
            .into_iter()
            .flatten()
            .any(|(bond, state)| {
                if state["active"] != true
                    || !(state["tier"].as_i64().is_some_and(|tier| tier >= 2)
                        || state["count"].as_i64().is_some_and(|count| count >= 6))
                {
                    return false;
                }
                let original = self
                    .gd
                    .bond(bond)
                    .and_then(|record| record["effectId"].as_str());
                let effect = original
                    .and_then(|id| input["bondEffectOverrides"][id].as_str())
                    .or(original);
                matches!(effect, Some("bondeffect_kazimierz_2" | "bondeffect_egir_2"))
            })
    }

    fn regulation_bench(&self, seat: usize) -> Vec<Value> {
        let ps = &self.players[seat];
        ps.hand
            .iter()
            .enumerate()
            .filter_map(|(idx, p)| {
                let piece = p.as_ref().filter(|p| p.kind == PieceKind::Chess)?;
                ps.chess(&self.gd, &piece.id)?;
                let mut row = crate::battle_input::chess_input(self, ps, piece);
                row["idx"] = json!(idx);
                row["bonds"] = json!(piece_bonds(&self.gd, ps, piece));
                Some(row)
            })
            .collect()
    }
}

impl PlayerState {
    pub(crate) fn recompute(
        &mut self,
        gd: &GameData,
        state: &MatchState,
        events: &mut Vec<EffectEvent>,
    ) {
        let field = state.deploy_field_of(self);
        self.legality_stale |= self
            .deploy_field
            .as_deref()
            .is_some_and(|prev| prev != field);
        self.deploy_field = Some(field.into());
        if self.legality_stale {
            let map = crate::board::build_deploy_map(
                state.stage_id.as_deref().and_then(|id| gd.stage(id)),
                &self.device_overrides,
                &self.tile_overrides,
                field,
            );
            self.evict_illegal(gd, &map, state.round, state.is_prep());
        }
        self.lift_out_of_range(gd, state.is_prep());
        self.fill_hand_from_temp(state.is_prep());
        let (activated, deactivated) = refresh_bonds(gd, self);
        if !activated.is_empty() || !deactivated.is_empty() {
            events.push(EffectEvent {
                hook: "onActiveBonds",
                piece: None,
                data: json!({"activated":activated,"deactivated":deactivated}),
            });
        }
    }
}
