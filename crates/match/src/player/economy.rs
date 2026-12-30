use super::{
    acquire::{ItemGain, diy_entries},
    pieces::Stow,
    placement::{MoveError, MoveResult},
};
use crate::{
    array,
    bonds_meta::LAYER_CAP,
    builtin_meta::gear_due,
    map_piece,
    match_state::Match,
    number,
    player_state::{PieceKind, PlayerState},
    pool::RollOptions,
    truthy,
};
use serde_json::{Map, Value, json};
use simcore_season::bonds::CountMode;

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

    /// A pending reward takes the place of the shop's goods and nothing else: until it is taken, or lapses with the
    /// rest, the player can neither buy, refresh nor freeze them. The shelf folds away, and moving, selling,
    /// equipping, arts, levelling up and the commands not marked `unusableAtSpecialRecruit` stay open, so a full
    /// bench is cleared before the pick.
    pub(crate) fn reward_page(&self, player: usize) -> MoveResult {
        if self
            .players
            .get(player)
            .is_some_and(|ps| !ps.offers.is_empty())
        {
            return Err(MoveError("BAD_TARGET", Some("reward pending")));
        }
        Ok(())
    }

    pub fn add_layers(
        &mut self,
        player: usize,
        bond: &str,
        n: f64,
        require_active: bool,
        reason: &str,
    ) -> f64 {
        // A core bond left out of the match still takes grants that need no activation.
        // Some bonds never hold layers: every grant to them is lost.
        if self.gd.bond(bond).is_none() || self.gd.no_stack(bond) || !n.is_finite() || n <= 0. {
            return 0.;
        }
        let active = |ps: &PlayerState| ps.bonds.get(bond).is_some_and(|b| b.active);
        // 远见, 奇迹 and 投资人 count the bench as well: no move changes whether they are active.
        let fielded = self
            .gd
            .bond_rules
            .index
            .get(bond)
            .is_none_or(|&i| !matches!(self.gd.bond_rules.rules[i].count, CountMode::Owned));
        if require_active
            && !active(if fielded {
                self.lineup(player)
            } else {
                &self.players[player]
            })
        {
            return 0.;
        }
        let gear = gear_due(self, player, bond);
        let ps = &mut self.players[player];
        let before = ps.layers.get(bond).copied().unwrap_or(0.);
        let add = n.floor().min(LAYER_CAP - before);
        if add <= 0. {
            return 0.;
        }
        ps.layers.insert(bond.into(), before + add);
        self.recompute_player(player);
        // An active bond pays for the step at once, an inactive one owes it.
        if !active(&self.players[player]) && gear_due(self, player, bond) > gear {
            self.lineup(player);
        }
        self.emit_effect(
            player,
            "onLayers",
            json!({"bondId":bond,"from":before,"to":before+add,"reason":reason}),
        );
        add
    }

    pub(crate) fn simple_price(&self, player: usize, slot: &Value) -> Option<f64> {
        if let Some(price) = slot["pinnedPrice"].as_f64() {
            return Some(price);
        }
        (!crate::builtin_meta::needs_price_hook(self, player, slot))
            .then(|| Self::rounded_price(slot, &slot["basePrice"]))
    }

    pub fn price_of(&mut self, player: usize, slot: &Value) -> f64 {
        if slot.is_null() {
            return 0.;
        }
        // The price tag read from outside.
        if let Some(price) = slot["pinnedPrice"].as_f64() {
            return price;
        }
        let event = self.emit_effect(
            player,
            "onPrice",
            json!({"slot":slot,"kind":slot["kind"],"id":slot["id"],"price":slot["basePrice"]}),
        );
        Self::rounded_price(slot, &event["price"])
    }

    fn rounded_price(slot: &Value, value: &Value) -> f64 {
        let price = number(value);
        if price.is_finite() {
            (price + 0.5).floor().max(0.)
        } else {
            number(&slot["basePrice"])
        }
    }

    pub fn roll_shop(&mut self, player: usize, keep_frozen: bool) {
        let shop = &mut self.players[player].shop;
        let level = shop.level;
        let layout = self.gd.shop_slots(level);
        let (n_chess, n_item) = layout_counts(&layout, 0);
        let (old_chess, _) = layout_counts(
            shop.extra.get("layout").unwrap_or(&Value::Null),
            shop.slots.len(),
        );
        let mut old = std::mem::take(&mut shop.slots);
        let mut keep = |index: usize, kind: &str| {
            old.get_mut(index)
                .filter(|s| {
                    keep_frozen && s["kind"] == kind && !truthy(&s["sold"]) && truthy(&s["frozen"])
                })
                .map(Value::take)
        };
        let extra = diy_entries(&self.players[player], true);
        let draw = self.pool.chess_draw(&RollOptions {
            max_tier: level,
            extra: &extra,
            ..Default::default()
        });
        let mut slots = Vec::with_capacity(n_chess + n_item);
        for i in 0..n_chess {
            slots.push(
                if let Some(kept) = (i < old_chess).then(|| keep(i, "chess")).flatten() {
                    kept
                } else {
                    draw(&mut self.rng.shop).map_or(Value::Null, |id| {
                        shop_slot("chess", id, self.gd.chess_price(id))
                    })
                },
            );
        }
        drop(draw);
        if n_item != 0 {
            let stock = self.owned_stock();
            let owned: Vec<_> = stock.iter().collect();
            for i in 0..n_item {
                slots.push(keep(old_chess + i, "item").unwrap_or_else(|| {
                    self.item_pool
                        .roll_shop_item(&mut self.rng.shop, level, &owned, None)
                        .map_or(Value::Null, |id| {
                            shop_slot("item", id, self.gd.item_price(id))
                        })
                }));
            }
        }
        let shop = &mut self.players[player].shop;
        shop.slots = slots;
        shop.extra.insert("layout".into(), layout);
        for slot in shop.slots.iter_mut().filter(|s| !s.is_null()) {
            slot["frozen"] = json!(shop.frozen);
        }
    }

    /// A special refresh from a trait waits for the player's next refresh; a new round's goods leave it pending.
    fn apply_bond_refresh(&mut self, player: usize) {
        let ps = &mut self.players[player];
        let (n_chess, _) = layout_counts(&self.gd.shop_slots(ps.shop.level), 0);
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
        for i in 0..n_chess {
            if found >= need {
                break;
            }
            if slots[i]["id"].as_str().is_some_and(has_bond) {
                continue;
            }
            let in_bond = |id: &str, _: &_| has_bond(id);
            let opts = RollOptions {
                max_tier: ps.shop.level,
                extra: &extra,
                filter: Some(&in_bond),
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
        if ps.hand_slot(kind).is_none() {
            return Err(HAND_FULL);
        }
        Ok(kind)
    }

    pub fn buy(&mut self, player: usize, idx: usize) -> MoveResult {
        self.gate(player)?;
        self.reward_page(player)?;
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
        let price = self
            .simple_price(player, &slot)
            .unwrap_or_else(|| self.price_of(player, &slot));
        if self.players[player].funds < price {
            return Err(NO_FUNDS);
        }
        let kind = self.validate_offered_piece(player, &slot)?;
        let ps = &mut self.players[player];
        ps.spend(price);
        slot["sold"] = json!(true);
        ps.shop.slots[idx] = slot.clone();
        let id = slot["id"].as_str().unwrap();
        let upgraded = self.take_purchase_upgrade(player, kind, id);
        let id = upgraded.as_deref().unwrap_or(id);
        let uid = match kind {
            PieceKind::Chess => self.acquire_chess(player, id, true, "buy"),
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
            json!({"slot":slot,"price":price,"kind":kind}),
        );
        self.sync_command(player);
        self.recompute_player(player);
        Ok(())
    }

    /// 升华 and 整备: the next operator or item bought is an elite or advanced one, so it completes no merge.
    fn take_purchase_upgrade(&mut self, player: usize, kind: PieceKind, id: &str) -> Option<String> {
        let key = match kind {
            PieceKind::Chess => "effect:builtin_next_buy_elite",
            _ => "effect:builtin_next_buy_golden_item",
        };
        let at = self.players[player].effects.iter().position(|r| r["key"] == key)?;
        let upgraded = match kind {
            PieceKind::Chess if self.gd.is_golden(id) => None,
            PieceKind::Chess => self.gd.golden_id_of(id).map(|id| id.into_owned()),
            _ => self.item_upgrade(id).filter(|id| self.can_gain_item(id)).map(str::to_owned),
        }?;
        let effects = &mut self.players[player].effects;
        let left = number(&effects[at]["counter"]) - 1.;
        if left > 0. {
            effects[at]["counter"] = json!(left);
        } else {
            effects.remove(at);
        }
        Some(upgraded)
    }

    pub fn refresh(&mut self, player: usize) -> MoveResult {
        self.gate(player)?;
        self.reward_page(player)?;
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
        self.after_refresh(player, free, price);
        self.apply_bond_refresh(player);
        self.sync_command(player);
        Ok(())
    }

    /// Count a refresh the player caused, by the button or by an item, and fire its effects.
    pub(crate) fn after_refresh(&mut self, player: usize, free: bool, price: f64) {
        let ps = &mut self.players[player];
        bump(&mut ps.stats, "refreshes", 1.);
        bump(&mut ps.round, "refreshes", 1.);
        let ev = json!({"slots":ps.shop.slots,"free":free,"price":price});
        self.emit_effect(player, "onRefresh", ev);
    }

    pub fn freeze(&mut self, player: usize) -> MoveResult {
        self.gate(player)?;
        self.reward_page(player)?;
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
        self.sync_command(player);
        Ok(())
    }

    pub fn sell(&mut self, player: usize, uid: u64) -> MoveResult {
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
            let _ = ps.stow(item, true, Stow::default());
        }
        ps.return_copies(&self.gd, &mut self.pool, &mut piece);
        let gain = ps.sell_price_of(&self.gd, &piece);
        let ev = self.dispatch_effect(player, "onSold", Some(piece), json!({"gain":gain}));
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

#[test]
fn frozen_slots_survive_layout_growth_and_only_fresh_slots_draw() {
    use crate::{gamedata::GameData, match_state::MatchOptions};
    use std::sync::Arc;

    let gd = Arc::new(GameData::new(
        Arc::new(json!({
            "config":{"modes":{"test":{"shopSlots":{"1":{"chess":3,"item":2}}}},
                "economy":{"itemPoolCopies":{"1":1}}},
            "chess":{"unit":{"visible":true,"tier":1}},
            "items":{"owned":{"itemType":"EQUIP","tier":1},"free":{"itemType":"EQUIP","tier":1}}
        })),
        "test",
    ));
    let seat = serde_json::from_value(json!({"playerId":"p","seat":0})).unwrap();
    let mut m = Match::new(gd, MatchOptions::default(), vec![seat]).unwrap();
    m.players[0].temp[0] = Some(m.state.new_piece(PieceKind::Item, "owned"));
    let shop = &mut m.players[0].shop;
    shop.level = 1;
    shop.extra
        .insert("layout".into(), json!({"chess":2,"item":1}));
    shop.slots = vec![
        json!({"kind":"chess","id":"kept","frozen":true}),
        json!({"kind":"chess","id":"sold","frozen":true,"sold":true}),
        json!({"kind":"item","id":"moved","frozen":true}),
    ];
    let mut expected = m.rng.shop;
    // Two fresh chess slots and one item slot.
    for _ in 0..3 {
        expected.draw();
    }
    m.roll_shop(0, true);
    let ids: Vec<_> = m.players[0]
        .shop
        .slots
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["kept", "unit", "unit", "moved", "free"]);
    assert_eq!(m.rng.shop.draw(), expected.draw());
}
