use super::{
    acquire::{ItemGain, diy_entries},
    pieces::Stow,
    placement::{MoveError, MoveResult},
};
use crate::{
    array,
    bonds_meta::{LAYER_CAP, compute_bonds},
    map_piece,
    match_state::Match,
    number,
    player_state::{PieceKind, PlayerState},
    pool::RollOptions,
    truthy,
};
use serde_json::{Map, Value, json};

pub(crate) const BAD_TARGET: MoveError = MoveError("BAD_TARGET", None);
pub(crate) const HAND_FULL: MoveError = MoveError("HAND_FULL", None);
pub(crate) const NO_FUNDS: MoveError = MoveError("NO_FUNDS", None);
pub(crate) const SOLD_OUT: MoveError = MoveError("SOLD_OUT", None);

pub(crate) fn bump(map: &mut Map<String, Value>, key: &str, by: f64) {
    let n = map.get(key).and_then(Value::as_f64).unwrap_or(0.);
    map.insert(key.into(), json!(n + by));
}

impl PlayerState {
    pub fn add_funds(&mut self, n: f64) -> f64 {
        if !n.is_finite() || n == 0. {
            return 0.;
        }
        let n = n.trunc();
        let before = self.funds;
        self.funds = (self.funds + n).max(0.);
        if n > 0. {
            bump(&mut self.stats, "fundsGained", n);
        }
        self.funds - before
    }

    pub fn spend(&mut self, n: f64) -> bool {
        let n = if n.is_finite() { n.trunc().max(0.) } else { 0. };
        if n > self.funds {
            return false;
        }
        self.funds -= n;
        bump(&mut self.stats, "gold", n);
        bump(&mut self.round, "spent", n);
        true
    }
}

impl Match {
    pub(crate) fn gate(&self, player: usize) -> MoveResult {
        self.state
            .prep_gate(self.players.get(player).ok_or(BAD_TARGET)?)
    }

    pub fn after_spend(&mut self, player: usize, amount: f64, reason: &str) {
        self.sync_command(player);
        if amount > 0. {
            self.emit_effect(
                player,
                "onSpend",
                json!({"amount":amount,"reason":reason,"total":self.players[player].stats["gold"]}),
            );
        }
    }

    pub fn add_layers(
        &mut self,
        player: usize,
        bond: &str,
        n: f64,
        require_active: bool,
        reason: &str,
    ) -> f64 {
        if self.bond_disabled_in_draw(bond) {
            return 0.;
        }
        let ps = &mut self.players[player];
        // A noStack bond never holds layers: every grant to it is lost (bondInfoDict noStack).
        if self.gd.bond(bond).is_none()
            || self.gd.no_stack(bond)
            || !n.is_finite()
            || n <= 0.
            || require_active && !ps.bonds.get(bond).is_some_and(|b| b.active)
        {
            return 0.;
        }
        let before = ps.layers.get(bond).copied().unwrap_or(0.);
        let add = n.floor().min(f64::from(LAYER_CAP) - before);
        if add <= 0. {
            return 0.;
        }
        ps.layers.insert(bond.into(), before + add);
        self.recompute_player(player);
        self.emit_effect(
            player,
            "onLayers",
            json!({"bondId":bond,"from":before,"to":before+add,"reason":reason}),
        );
        add
    }

    pub fn price_of(&mut self, player: usize, slot: &Value) -> f64 {
        if slot.is_null() {
            return 0.;
        }
        let event = self.emit_effect(
            player,
            "onPrice",
            json!({"slot":slot,"kind":slot["kind"],"id":slot["id"],"price":slot["basePrice"]}),
        );
        let price = number(&event["price"]);
        if price.is_finite() {
            (price + 0.5).floor().max(0.)
        } else {
            number(&slot["basePrice"])
        }
    }

    fn roll_chess_slot(&mut self, player: usize) -> Value {
        let ps = &self.players[player];
        let extra = diy_entries(ps, true);
        self.pool
            .roll(
                &mut self.rng.shop,
                &RollOptions {
                    max_tier: ps.shop.level,
                    extra: &extra,
                    ..Default::default()
                },
            )
            .map_or(Value::Null, |id| {
                shop_slot("chess", id, self.gd.chess_price(id))
            })
    }

    fn roll_item_slot(&mut self, player: usize) -> Value {
        let ps = &self.players[player];
        let owned = self.owned_stock();
        let bonds = (self.state.rules["shopBias"] == "bondBias")
            .then(|| compute_bonds(&self.gd, ps, &self.state.rules));
        let bias = bonds
            .iter()
            .flat_map(|b| b.iter())
            .filter(|(_, b)| b.active)
            .map(|(id, _)| id.as_str())
            .collect();
        self.pool
            .roll_item(
                &mut self.rng.shop,
                ps.shop.level,
                Some(&self.item_pool),
                &owned.iter().collect::<Vec<_>>(),
                &bias,
            )
            .map_or(Value::Null, |id| {
                shop_slot("item", id, self.gd.item_price(id))
            })
    }

    pub fn roll_shop(&mut self, player: usize, keep_frozen: bool) {
        let shop = &self.players[player].shop;
        let layout = self.gd.shop_slots(shop.level);
        let (n_chess, n_item) = layout_counts(&layout, 0);
        let (old_chess, _) = layout_counts(
            shop.extra.get("layout").unwrap_or(&Value::Null),
            shop.slots.len(),
        );
        let old = shop.slots.clone();
        let keep = |index: usize, kind: &str| {
            old.get(index)
                .filter(|s| {
                    keep_frozen && s["kind"] == kind && !truthy(&s["sold"]) && truthy(&s["frozen"])
                })
                .cloned()
        };
        let mut fresh = Vec::new();
        let mut slots = Vec::new();
        for i in 0..n_chess {
            slots.push(
                if let Some(kept) = (i < old_chess).then(|| keep(i, "chess")).flatten() {
                    kept
                } else {
                    fresh.push(i);
                    self.roll_chess_slot(player)
                },
            );
        }
        for i in 0..n_item {
            slots.push(keep(old_chess + i, "item").unwrap_or_else(|| self.roll_item_slot(player)));
        }
        let shop = &mut self.players[player].shop;
        shop.slots = slots;
        shop.extra.insert("layout".into(), layout);
        self.apply_bond_refresh(player, &fresh, n_chess);
        let shop = &mut self.players[player].shop;
        for slot in shop.slots.iter_mut().filter(|s| !s.is_null()) {
            slot["frozen"] = json!(shop.frozen);
        }
    }

    fn apply_bond_refresh(&mut self, player: usize, fresh: &[usize], n_chess: usize) {
        let ps = &mut self.players[player];
        let Some(jobs) = ps
            .shop
            .extra
            .get_mut("bondRefresh")
            .and_then(Value::as_array_mut)
            .filter(|v| !v.is_empty())
        else {
            return;
        };
        let job = jobs.remove(0);
        if jobs.is_empty() {
            ps.shop.extra.shift_remove("bondRefresh");
        }
        let Some(bond) = job["bond"].as_str() else {
            return;
        };
        let need = number(&job["count"]).floor() as usize;
        let gd = &self.gd;
        let mut slots = std::mem::take(&mut ps.shop.slots);
        let has_bond = |id: &str| {
            ps.chess(gd, id)
                .is_some_and(|r| array(&r["bonds"]).iter().any(|b| b == bond))
        };
        let mut found = slots
            .iter()
            .take(n_chess)
            .filter(|s| s["id"].as_str().is_some_and(has_bond))
            .count();
        let extra = diy_entries(ps, true);
        for &i in fresh.iter().rev() {
            if found >= need {
                break;
            }
            if truthy(&slots[i]["frozen"]) || slots[i]["id"].as_str().is_some_and(has_bond) {
                continue;
            }
            let filter = |id: &str, _: &_| has_bond(id);
            let opts = RollOptions {
                max_tier: ps.shop.level,
                extra: &extra,
                filter: Some(&filter),
                ..Default::default()
            };
            if let Some(id) = self.pool.roll(&mut self.rng.shop, &opts) {
                slots[i] = shop_slot("chess", id, gd.chess_price(id));
                found += 1;
            }
        }
        ps.shop.slots = slots;
    }

    fn open_level_slots(&mut self, player: usize) {
        let shop = &mut self.players[player].shop;
        let (n_chess, n_item) = layout_counts(&self.gd.shop_slots(shop.level), 0);
        let (old_chess, old_items) = layout_counts(
            shop.extra.get("layout").unwrap_or(&Value::Null),
            shop.slots.len(),
        );
        if n_chess <= old_chess && n_item <= old_items {
            return;
        }
        let mut items = shop.slots.split_off(old_chess.min(shop.slots.len()));
        shop.slots
            .resize(n_chess.max(shop.slots.len()), Value::Null);
        items.resize(n_item.max(items.len()), Value::Null);
        shop.extra.insert(
            "layout".into(),
            json!({"chess":shop.slots.len(),"item":items.len()}),
        );
        shop.slots.append(&mut items);
    }

    pub fn clear_unfrozen_shop(&mut self, player: usize) {
        for slot in &mut self.players[player].shop.slots {
            if !truthy(&slot["frozen"]) || truthy(&slot["sold"]) {
                *slot = Value::Null;
            }
        }
    }

    pub(crate) fn validate_offered_piece(
        &self,
        player: usize,
        slot: &Value,
    ) -> Result<PieceKind, MoveError> {
        let ps = &self.players[player];
        let id = slot["id"].as_str().ok_or(BAD_TARGET)?;
        let kind = match slot["kind"].as_str() {
            Some("chess")
                if ps.chess(&self.gd, id).is_some_and(|r| {
                    (!truthy(&r["isDiy"]) || truthy(&r["diyFor"])) && !self.chess_excluded(r)
                }) =>
            {
                PieceKind::Chess
            }
            Some("item") if self.gd.item(id).is_some() => PieceKind::Item,
            _ => return Err(BAD_TARGET),
        };
        if ps.hand_slot(&self.gd, kind).is_none() {
            return Err(HAND_FULL);
        }
        Ok(kind)
    }

    pub fn buy(&mut self, player: usize, idx: usize) -> MoveResult {
        if self.restrict_shop_during_offers
            && self.players.get(player).is_some_and(|ps| {
                !ps.offers.is_empty()
                    && ps
                        .shop
                        .slots
                        .get(idx)
                        .is_some_and(|slot| slot["kind"] != "item")
            })
        {
            return Err(crate::player::placement::MoveError(
                "BAD_TARGET",
                Some("reward pending"),
            ));
        }
        self.apply_buy(player, idx)
    }

    fn apply_buy(&mut self, player: usize, idx: usize) -> MoveResult {
        self.gate(player)?;
        let mut slot = self.players[player]
            .shop
            .slots
            .get(idx)
            .filter(|v| !v.is_null())
            .cloned()
            .ok_or(BAD_TARGET)?;
        if truthy(&slot["sold"]) {
            return Err(SOLD_OUT);
        }
        let price = self.price_of(player, &slot);
        if self.players[player].funds < price {
            return Err(NO_FUNDS);
        }
        let kind = self.validate_offered_piece(player, &slot)?;
        let ps = &mut self.players[player];
        ps.spend(price);
        slot["sold"] = json!(true);
        ps.shop.slots[idx] = slot.clone();
        let id = slot["id"].as_str().unwrap();
        let uid = match kind {
            PieceKind::Chess => self.acquire_chess(player, id, true, false, "buy", false),
            _ => self.acquire_item(
                player,
                id,
                ItemGain {
                    source: "buy",
                    displayed: true,
                    ..Default::default()
                },
            ),
        };
        let ps = &mut self.players[player];
        bump(&mut ps.stats, "buys", 1.);
        bump(&mut ps.round, "buys", 1.);
        let piece = uid.and_then(|uid| map_piece(ps, uid)).cloned();
        self.dispatch_effect(
            player,
            "onBuy",
            piece,
            None,
            json!({"slot":slot,"price":price,"kind":kind}),
            None,
        );
        self.after_spend(player, price, "buy");
        self.recompute_player(player);
        Ok(())
    }

    pub fn refresh(&mut self, player: usize) -> MoveResult {
        if self.restrict_shop_during_offers
            && self
                .players
                .get(player)
                .is_some_and(|ps| !ps.offers.is_empty())
        {
            return Err(crate::player::placement::MoveError(
                "BAD_TARGET",
                Some("reward pending"),
            ));
        }
        self.apply_refresh(player)
    }

    fn apply_refresh(&mut self, player: usize) -> MoveResult {
        self.gate(player)?;
        let ps = &mut self.players[player];
        let free = ps.shop.free_refreshes > 0;
        let price = if free { 0. } else { self.gd.refresh_price() };
        if free {
            ps.shop.free_refreshes -= 1;
        } else if !ps.spend(price) {
            return Err(NO_FUNDS);
        }
        ps.shop.frozen = false;
        self.roll_shop(player, false);
        let ps = &mut self.players[player];
        bump(&mut ps.stats, "refreshes", 1.);
        bump(&mut ps.round, "refreshes", 1.);
        let ev = json!({"slots":ps.shop.slots,"free":free,"price":price});
        self.emit_effect(player, "onRefresh", ev);
        self.after_spend(player, price, "refresh");
        Ok(())
    }

    pub fn freeze(&mut self, player: usize) -> MoveResult {
        if self.restrict_shop_during_offers
            && self
                .players
                .get(player)
                .is_some_and(|ps| !ps.offers.is_empty())
        {
            return Err(crate::player::placement::MoveError(
                "BAD_TARGET",
                Some("reward pending"),
            ));
        }
        self.apply_freeze(player)
    }

    fn apply_freeze(&mut self, player: usize) -> MoveResult {
        self.gate(player)?;
        let shop = &mut self.players[player].shop;
        shop.frozen = !shop.frozen;
        for s in shop
            .slots
            .iter_mut()
            .filter(|s| !s.is_null() && !truthy(&s["sold"]))
        {
            s["frozen"] = json!(shop.frozen);
        }
        Ok(())
    }

    pub fn level_up(&mut self, player: usize) -> MoveResult {
        self.apply_level_up(player)
    }

    fn apply_level_up(&mut self, player: usize) -> MoveResult {
        self.gate(player)?;
        let ps = &mut self.players[player];
        if ps.shop.level >= self.gd.max_shop_level() {
            return Err(MoveError("MAX_LEVEL", None));
        }
        let price = number(&ps.shop.upgrade_price).max(0.);
        if !ps.spend(price) {
            return Err(NO_FUNDS);
        }
        ps.shop.level += 1;
        let level = ps.shop.level;
        ps.shop.upgrade_price = json!(self.gd.upgrade_base(level).unwrap_or(0.));
        self.open_level_slots(player);
        self.emit_effect(player, "onLevelUp", json!({"level":level,"price":price}));
        self.after_spend(player, price, "levelUp");
        Ok(())
    }

    pub fn sell(&mut self, player: usize, uid: u64) -> MoveResult {
        self.apply_sell(player, uid)
    }

    fn apply_sell(&mut self, player: usize, uid: u64) -> MoveResult {
        self.gate(player)?;
        let ps = &mut self.players[player];
        let loc = ps.find(uid).ok_or(BAD_TARGET)?;
        match ps.piece_at(loc).unwrap().kind {
            PieceKind::Item => return Err(MoveError("BAD_TARGET", Some("items cannot be sold"))),
            PieceKind::Token => return Err(MoveError("BAD_TARGET", Some("tokens cannot be sold"))),
            PieceKind::Chess => {}
        }
        let mut piece = ps.detach(loc).unwrap();
        ps.remove_tokens_of(uid);
        for item in piece.items.replace(Vec::new()).into_iter().flatten() {
            let _ = ps.stow(&self.gd, item, true, Stow::default());
        }
        ps.return_copies(&self.gd, &mut self.pool, &mut piece);
        let gain = ps.sell_price_of(&self.gd, &piece);
        let ev = self.dispatch_effect(
            player,
            "onSold",
            Some(piece),
            None,
            json!({"gain":gain}),
            None,
        );
        let ps = &mut self.players[player];
        ps.add_funds(ev["gain"].as_f64().map_or(1., |n| n.max(0.)));
        bump(&mut ps.stats, "sells", 1.);
        bump(&mut ps.round, "sells", 1.);
        self.check_item_merges(player, false);
        self.recompute_player(player);
        Ok(())
    }
}

fn layout_counts(layout: &Value, fallback: usize) -> (usize, usize) {
    (
        layout["chess"].as_u64().map_or(fallback, |n| n as usize),
        layout["item"].as_u64().unwrap_or(0) as usize,
    )
}
fn shop_slot(kind: &str, id: &str, price: f64) -> Value {
    json!({"kind":kind,"id":id,"basePrice":price,"frozen":false,"sold":false})
}
