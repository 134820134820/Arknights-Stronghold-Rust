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
        self.gate(player)?;
        let ps = &self.players[player];
        let offer = ps
            .offers
            .first()
            .ok_or(MoveError("BAD_TARGET", Some("no reward")))?;
        let slot = array(&offer["slots"]).get(idx).ok_or(BAD_TARGET)?.clone();
        if slot.is_null() || truthy(&slot["sold"]) {
            return Err(SOLD_OUT);
        }
        let kind = self.validate_offered_piece(player, &slot)?;
        let price = slot["price"].as_f64().unwrap_or(0.).trunc().max(0.);
        if ps.funds < price {
            return Err(NO_FUNDS);
        }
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
            self.acquire_item(
                player,
                id,
                ItemGain {
                    source: "reward",
                    displayed: true,
                    ..Default::default()
                },
            );
        } else {
            self.acquire_chess(player, id, true, "reward");
        }
        self.sync_command(player);
        self.recompute_player(player);
        Ok(())
    }

    pub(crate) fn ready_gate(&self, player: usize, on: bool) -> MoveResult {
        let ps = self.players.get(player).ok_or(BAD_TARGET)?;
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
        // An overflowing equipment bar does not block ready; what is still there is destroyed when the
        // battle starts (`end_player_prep` -> `resolve_temp`).
        Ok(())
    }

    pub fn set_ready(&mut self, player: usize, on: bool) -> MoveResult {
        self.ready_gate(player, on)?;
        let ps = &mut self.players[player];
        if ps.ready == on {
            return Ok(());
        }
        ps.ready = on;
        if !on {
            let due: Vec<_> = ps
                .temp_pieces()
                .filter(|p| ps.temp_due(p.uid) > f64::from(ps.preps_ended))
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
        Ok(())
    }

    pub fn resolve_temp(&mut self, player: usize) {
        let ps = &self.players[player];
        let due: Vec<_> = ps
            .temp_pieces()
            .filter(|p| ps.temp_due(p.uid) <= f64::from(ps.preps_ended))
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
            }
        }
        if !due.is_empty() {
            self.recompute_player(player);
        }
    }
}

fn action_index(v: &Value) -> Result<usize, MoveError> {
    v.as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(BAD_TARGET)
}

impl Match {
    /// Parse one seat-local player action. There is no action that forces the
    /// whole phase to end: Flow advances once every living seat is ready.
    pub fn step_preparation(&mut self, seat: usize, action: &Value) -> MoveResult {
        self.gate(seat)?;
        let args = action.as_array().ok_or(BAD_TARGET)?;
        let command = args.first().and_then(Value::as_str).ok_or(BAD_TARGET)?;
        // The same modal order as the visible action list. No action resolves
        // another choice. A pending reward is no modal: it only closes the shop
        // (`reward_page`), and an explicit end leaves it unclaimed.
        let ps = &self.players[seat];
        if !ps.personal_choice.is_null() {
            if command != "pickPersonalChoice" {
                return Err(MoveError("BAD_TARGET", Some("personal choice pending")));
            }
        } else if !ps.command_drafts.is_empty() {
            if command != "pickCommand" {
                return Err(MoveError("BAD_TARGET", Some("command choice pending")));
            }
        }
        // Pieces hidden behind the equipment bar are out of the player's reach.
        let hidden = &ps.temp[ps.visible_temp().len()..];
        let uid = |i: usize| {
            action[i]
                .as_u64()
                .filter(|&uid| !hidden.iter().flatten().any(|p| p.uid == uid))
                .ok_or(BAD_TARGET)
        };
        let text = |i: usize| action[i].as_str().ok_or(BAD_TARGET);
        let index = |i: usize| action_index(&action[i]);
        match (command, args.len()) {
            ("buy", 2) => self.buy(seat, index(1)?),
            ("sell", 2) => self.sell(seat, uid(1)?),
            ("refresh", 1) => self.refresh(seat),
            ("freeze", 1) => self.freeze(seat),
            ("levelUp", 1) => self.level_up(seat),
            ("pickReward", 2) => self.pick_reward(seat, index(1)?),
            ("useCommand", 3) if action[2].is_object() => {
                self.use_command(seat, text(1)?, &action[2])
            }
            ("pickPersonalChoice", 3) => self.pick_personal_choice(seat, index(1)?, text(2)?),
            ("pickCommand", 3) => self.pick_command(seat, text(1)?, index(2)?),
            ("equip", 3) => self.equip(seat, uid(1)?, uid(2)?, None),
            ("equip", 4) => self.equip(seat, uid(1)?, uid(2)?, Some(uid(3)?)),
            ("destroy", 2) => self.destroy_item(seat, uid(1)?),
            ("move", 4)
                if action[2].as_object().is_some_and(|t| t.len() == 3)
                    && action[2]["area"] == "board"
                    && action[2]["row"].is_i64()
                    && action[2]["col"].is_i64()
                    && action[3].is_string() =>
            {
                self.move_piece(seat, uid(1)?, &action[2], Some(&action[3]))
            }
            ("move", 3)
                if action[2].as_object().is_some_and(|t| t.len() == 2)
                    && matches!(action[2]["area"].as_str(), Some("hand" | "temp"))
                    && action[2]["idx"].is_u64() =>
            {
                self.move_piece(seat, uid(1)?, &action[2], None)
            }
            ("end", 1) => self.set_ready(seat, true),
            _ => Err(MoveError(
                "BAD_TARGET",
                Some("unknown or malformed preparation action"),
            )),
        }
    }
}
