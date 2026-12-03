use super::{
    acquire::ItemGain,
    economy::{BAD_TARGET, NO_FUNDS, SOLD_OUT},
    pieces::Area,
    placement::{MoveError, MoveResult},
};
use crate::{array, int, match_state::Match, player_state::PieceKind, truthy};
use serde_json::{Value, json};

impl Match {
    pub fn pick_reward(&mut self, player: usize, idx: usize) -> MoveResult {
        self.apply_pick_reward(player, idx)
    }

    pub(crate) fn reward_terms(
        &self,
        player: usize,
        idx: usize,
    ) -> Result<(PieceKind, f64), MoveError> {
        self.gate(player)?;
        let ps = &self.players[player];
        let offer = ps
            .offers
            .first()
            .ok_or(MoveError("BAD_TARGET", Some("no reward")))?;
        let slot = array(&offer["slots"]).get(idx).ok_or(BAD_TARGET)?;
        if slot.is_null() || truthy(&slot["sold"]) {
            return Err(SOLD_OUT);
        }
        let kind = self.validate_offered_piece(player, slot)?;
        let price = slot["price"].as_f64().unwrap_or(0.).trunc().max(0.);
        if ps.funds < price {
            return Err(NO_FUNDS);
        }
        Ok((kind, price))
    }
    fn apply_pick_reward(&mut self, player: usize, idx: usize) -> MoveResult {
        let (kind, price) = self.reward_terms(player, idx)?;
        let offer = &self.players[player].offers[0];
        let slot = offer["slots"][idx].clone();
        let cathy = offer["source"] == "band:band_cathy";
        let ps = &mut self.players[player];
        let offer = &mut ps.offers[0];
        offer["slots"][idx]["sold"] = json!(true);
        if let Some(picks) = int(&offer["picks"]).filter(|&n| n > 1) {
            let taken = int(&offer["taken"]).unwrap_or(0) + 1;
            offer["taken"] = json!(taken);
            if taken >= picks || array(&offer["slots"]).iter().all(|s| truthy(&s["sold"])) {
                ps.offers.remove(0);
            }
        } else {
            ps.offers.remove(0);
        }
        if price > 0. {
            ps.spend(price);
        }
        let id = slot["id"].as_str().unwrap();
        if kind == PieceKind::Item {
            if self
                .acquire_item(
                    player,
                    id,
                    ItemGain {
                        source: "reward",
                        displayed: true,
                        ..Default::default()
                    },
                )
                .is_some()
                && cathy
                && crate::builtin_meta::is_mutation_cell(&self.gd, id)
            {
                let ps = &mut self.players[player];
                ps.counters.insert("band:cathy:cellTaken".into(), json!(1));
                for offer in ps
                    .offers
                    .iter_mut()
                    .filter(|o| o["source"] == "band:band_cathy")
                {
                    if let Some(a) = offer["slots"].as_array_mut() {
                        a.retain(|s| s["id"] != id);
                    }
                }
                ps.offers.retain(|o| !array(&o["slots"]).is_empty());
            }
        } else {
            self.acquire_chess(player, id, true, false, "reward", false);
        }
        self.after_spend(player, price, "reward");
        self.recompute_player(player);
        Ok(())
    }

    pub fn set_ready(&mut self, player: usize, on: bool) -> MoveResult {
        self.apply_set_ready(player, on)
    }

    fn apply_set_ready(&mut self, player: usize, on: bool) -> MoveResult {
        let ps = self.players.get_mut(player).ok_or(BAD_TARGET)?;
        if !ps.alive {
            return Err(MoveError("ELIMINATED", None));
        }
        if !self.state.is_prep() {
            return Err(MoveError("WRONG_PHASE", None));
        }
        if on && !ps.personal_choice.is_null() {
            return Err(MoveError("BAD_TARGET", Some("personal choice pending")));
        }
        if on && !ps.command_drafts.is_empty() {
            return Err(MoveError("BAD_TARGET", Some("command choice pending")));
        }
        if on && !ps.temp_empty(&self.gd) {
            return Err(MoveError("TEMP_NOT_EMPTY", None));
        }
        if ps.ready == on {
            return Ok(());
        }
        ps.ready = on;
        if !on {
            let due: Vec<_> = ps
                .temp_pieces(&self.gd)
                .into_iter()
                .filter(|p| ps.temp_due(&self.gd, p.uid) > f64::from(ps.preps_ended))
                .map(|p| p.uid)
                .collect();
            for uid in due {
                ps.set_temp_due(uid, ps.preps_ended);
            }
            // Un-readying: a promotion reward queued while ready can be acted on now, so it is due at this prep.
            let now = i64::from(ps.preps_ended);
            for offer in &mut ps.offers {
                if offer["due"].as_i64().is_some_and(|due| due > now) {
                    offer["due"] = json!(now);
                }
            }
        }
        if on
            && !self
                .state
                .deferred
                .get("_prepEndQueued")
                .is_some_and(truthy)
            && self.players.iter().filter(|p| p.alive).all(|p| p.ready)
        {
            self.state
                .deferred
                .insert("_prepEndQueued".into(), json!(true));
            self.later(0., crate::match_state::MatchEvent::PrepReady);
        }
        Ok(())
    }

    pub fn resolve_temp(&mut self, player: usize) {
        let ps = &self.players[player];
        let due: Vec<_> = if ps.equip_hand(&self.gd) {
            ps.temp_pieces(&self.gd)
        } else {
            ps.temp.iter().flatten().collect()
        }
        .into_iter()
        .filter(|p| ps.temp_due(&self.gd, p.uid) <= f64::from(ps.preps_ended))
        .map(|p| p.uid)
        .collect();
        for uid in &due {
            let ps = &mut self.players[player];
            let Some(loc) = ps.find(*uid).filter(|l| matches!(l.area, Area::Temp(_))) else {
                continue;
            };
            let mut piece = ps.detach(loc).unwrap();
            if piece.kind == PieceKind::Chess {
                ps.remove_tokens_of(*uid);
                ps.return_copies(&self.gd, &mut self.pool, &mut piece);
                for item in piece.items.iter().flatten() {
                    self.release_item_stock(item);
                }
            } else {
                self.release_item_stock(&piece);
            }
        }
        if !due.is_empty() {
            self.recompute_player(player);
        }
    }
}

pub(crate) fn action_index(v: &Value) -> Result<usize, MoveError> {
    int(v)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(BAD_TARGET)
}

impl Match {
    pub fn step_preparation(&mut self, seat: usize, action: &Value) -> MoveResult {
        let uid = || action[1].as_u64().ok_or(BAD_TARGET);
        let idx = || action_index(&action[1]);
        let text = |i: usize| action[i].as_str().ok_or(BAD_TARGET);
        match text(0)? {
            "buy" | "buyItem" => {
                self.buy(seat, idx()?)?;
            }
            "sell" => {
                self.sell(seat, uid()?)?;
            }
            "refresh" => {
                self.refresh(seat)?;
            }
            "freeze" => {
                self.freeze(seat)?;
            }
            "levelUp" => {
                self.level_up(seat)?;
            }
            "pickReward" => {
                self.pick_reward(seat, idx()?)?;
            }
            "useCommand" => {
                let target = match action[2].as_str() {
                    None if action[2].is_object() => action[2].clone(),
                    Some("uid") => json!({"uid":action[3]}),
                    Some("slot") => json!({"slot":action[3]}),
                    Some("tile") => json!({"row":action[3],"col":action[4]}),
                    None if action.get(2).is_none() => json!({}),
                    Some(_) | None => return Err(BAD_TARGET),
                };
                self.use_command(seat, text(1)?, &target)?;
            }
            "pickCard" if self.state.phase != crate::match_state::Phase::SpDraft => {
                let ps = self.players.get(seat).ok_or(BAD_TARGET)?;
                if let Some(id) = ps
                    .command_drafts
                    .first()
                    .and_then(|d| d["id"].as_str())
                    .map(str::to_owned)
                {
                    self.pick_command(seat, &id, idx()?)?;
                } else if let Some(id) = ps.personal_choice["id"].as_str().map(str::to_owned) {
                    self.pick_personal_choice(seat, idx()?, &id)?;
                } else {
                    return Err(BAD_TARGET);
                }
            }
            "pickCard" => self.pick_sp_card(seat, idx()?)?,
            "pickCommand" => self.pick_command(seat, text(1)?, action_index(&action[2])?)?,
            "pickPersonalChoice" => self.pick_personal_choice(seat, idx()?, text(2)?)?,
            "equip" => self.equip(
                seat,
                uid()?,
                action[2].as_u64().ok_or(BAD_TARGET)?,
                action[3].as_u64(),
            )?,
            "useArt" => self.use_art(
                seat,
                uid()?,
                (
                    int(&action[2]).ok_or(BAD_TARGET)?,
                    int(&action[3]).ok_or(BAD_TARGET)?,
                ),
                &action[4],
            )?,
            "destroy" => self.destroy_item(seat, uid()?)?,
            "unequip" => self.unequip(seat, uid()?)?,
            "move" => self.move_piece(seat, uid()?, &action[2], action.get(3))?,
            "end" => self.set_ready(seat, true)?,
            "setReady" => self.set_ready(seat, action[1].as_bool().ok_or(BAD_TARGET)?)?,
            _ => return Err(BAD_TARGET),
        }
        Ok(())
    }
}
