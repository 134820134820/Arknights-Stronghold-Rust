use super::pieces::grant_tokens_for;
use crate::{
    array,
    bonds_meta::{BondStates, activated_layers, bond_snapshot, bonds_with_gains, compute_bonds},
    flow::infra::EffectEvent,
    gamedata::GameData,
    match_state::{Match, MatchState},
    player_state::{PieceKind, PlayerState},
    preview::player_battle_input,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

impl Match {
    pub fn start_player_round(&mut self, seat: usize, round: i32) {
        let ps = &mut self.players[seat];
        ps.round = ["refreshes", "buys", "sells", "spent", "gainedChess", "arts"]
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
        let pieces: Vec<_> = ps
            .board
            .iter()
            .filter(|(_, p)| p.kind == PieceKind::Chess)
            .map(|(_, p)| p.clone())
            .collect();
        for p in &pieces {
            grant_tokens_for(&self.gd, &mut self.state, ps, p);
        }
        self.roll_shop(seat, true);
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
        // Promotion rewards due at this prep lapse unpicked (mark_promotion_offer); a multi-pick one as a whole.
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
            self.release_item_stock(&p);
            for item in p.items.iter().flatten() {
                self.release_item_stock(item);
            }
        }
        let ps = &mut self.players[seat];
        ps.temp_due.clear();
        ps.offers.clear();
        ps.bounties.clear();
        ps.personal_choice = Value::Null;
        ps.shop.slots.clear();
        ps.funds = 0.;
        ps.pending_funds = 0.;
        self.recompute_player(seat);
    }

    pub fn recompute_player(&mut self, seat: usize) {
        let start = self.effect_events.len();
        self.players[seat].recompute(&self.gd, &self.state, &mut self.effect_events);
        self.sync_command(seat);
        self.run_queued_effects(start);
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
            // Assumed: the 联防 battle starts from the layers the player's own battle reached, temporary ones
            // included (the client keeps one GarrisonBond per bond across BATTLE and HELP_BATTLE; no layer
            // gains there, so they stay as they are).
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
        if let Some(bench) = self.regulation_bench(seat) {
            input["bench"] = json!(bench);
        }
        input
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

    fn regulation_bench(&self, seat: usize) -> Option<Vec<Value>> {
        if !self.board_needs_bench(seat) {
            return None;
        }
        let ps = &self.players[seat];
        Some(
            ps.hand
                .iter()
                .enumerate()
                .filter_map(|(idx, p)| {
                    let piece = p.as_ref().filter(|p| p.kind == PieceKind::Chess)?;
                    let record = ps.chess(&self.gd, &piece.id)?;
                    let mut row = crate::preview::chess_input(self, ps, piece);
                    row.as_object_mut().unwrap().extend(Map::from_iter([
                        ("idx".into(), json!(idx)),
                        ("bonds".into(), json!(array(&record["bonds"]))),
                    ]));
                    Some(row)
                })
                .collect(),
        )
    }
}

impl PlayerState {
    pub fn recompute(&mut self, gd: &GameData, state: &MatchState, events: &mut Vec<EffectEvent>) {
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
        self.fill_hand_from_temp(gd, state.is_prep());
        let next = compute_bonds(gd, self, &state.rules);
        let before = std::mem::replace(&mut self.bonds, next);
        self.report_active_bonds(gd, &before, events);
    }

    fn report_active_bonds(
        &self,
        gd: &GameData,
        before: &BondStates,
        events: &mut Vec<EffectEvent>,
    ) {
        let mut activated = Vec::new();
        let mut deactivated = Vec::new();
        if self.alive {
            for id in &gd.bond_ids {
                match (
                    before.get(id).is_some_and(|b| b.active),
                    self.bonds.get(id).is_some_and(|b| b.active),
                ) {
                    (false, true) => activated.push(id),
                    (true, false) => deactivated.push(id),
                    _ => {}
                }
            }
        }
        if !activated.is_empty() || !deactivated.is_empty() {
            events.push(EffectEvent {
                player_id: self.player_id.clone(),
                hook: "onActiveBonds",
                piece: None,
                holder_uid: None,
                data: json!({"activated":activated,"deactivated":deactivated}),
            });
        }
    }
}
