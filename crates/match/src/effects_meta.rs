//! # Preparation effect dispatch
//!
//! Each dispatch is synchronous and scoped to one seat. Handlers share a
//! mutable event. Nested actions finish their own dispatch before the outer handler resumes.
//!
//! | Trigger | Hook and event fields |
//! | --- | --- |
//! | A piece is granted or bought | `onGain {piece, kind, source}` (surviving chess after merges, incoming
//! item after item merge attempt, omitted for silent gains) |
//! | Chess merge | `onMerge {kind: "chess", piece, baseId, consumed, area}` |
//! | Item merge | `onMerge {kind: "item", piece, itemId, consumed}` |
//! | Shop price lookup | `onPrice {slot, kind, id, price}` (before funds check, mutable price) |
//! | Shop purchase | `onBuy {piece, slot, price, kind}` after acquisition, then command sync,
//! then recompute |
//! | Sold chess | `onSold {piece, gain}` after removal, item returns and stock return, before crediting mutable gain |
//! | Manual refresh | `onRefresh {slots, free, price}` after rolling, followed by command sync |
//! | Shop upgrade | `onLevelUp {level, price}` after opening slots, followed by command sync |
//! | Freeze toggle | Updates shop and unsold cards directly |
//! | Layer increase | Recompute first, then `onLayers {bondId, from, to, reason}` |
//! | Active bond set changes | `onActiveBonds {activated, deactivated}` after replacing the active-set snapshot |
//! | Round income | `onIncome {round, income, pending}` after clearing pending funds, before crediting the
//! modified amounts |
//! | Round or prep boundary | `onRoundStart`, `onPrepStart`, `onPrepEnd` with `{round}` |
//! | Equip | Item-only `onEquip {item, target, golden, consumed}` with mutable `keep, error, detail` for consumables |
//! | Use strategy command | Runs the command plan directly, then syncs its counters |
//! | Battle input | `onBattleStart {input, kind, round, spawns?, waveSpawns?, routes?, side?}` (mutable input) |
//! | Combat result | `onBattleResult {result, lpLoss, perfect, unite? / boss?}` |
//!
//! The general order is global rules, selected band (or its current command), active bonds in
//! season order, garrisons, equipped items, then persistent effects in list order. A price lookup
//! runs the priced chess's garrisons first, then the global rules, the band and visiShip.
//!
//! Garrison order follows the record's garrison IDs, with owners from board reading order,
//! then hand. Gain and sale use the event piece. Price uses the shop slot. Refresh snapshots
//! board and hand before any handlers and still visits the copies consumed by a merge during
//! that dispatch. Chess gained during refresh waits for the next refresh. Hand garrisons
//! requiring board position are skipped. Active investShip repeats gain garrisons according
//! to its blackboard and milestone (default two, three at 100 layers).
//!
//! Equipped items snapshot holder/item pairs in board reading order, then hand and temp,
//! immediately before the first item handler. At execution both the holder and attachment
//! must still exist. Persistent effects take their own list snapshot at the start of that
//! stage. Item-specific hooks go directly to the target item.
//!
//! The depth limit is six (`MAX_DEPTH`). Prep-end dispatch defers item merging throughout its
//! nested calls. Defeated seats use the separate round-start dispatch, which runs only their
//! outstanding gifts.

use crate::{
    array, int, map_piece,
    match_state::Match,
    player::pieces::Area,
    player_state::{Piece, PieceKind},
    truthy,
};
use serde_json::{Value, json};

// Deepest nesting of effect dispatches.
pub const MAX_DEPTH: usize = 6;

#[derive(Clone, Default)]
pub(crate) struct EffectDispatch {
    depth: usize,
    pub(crate) prep_end: Vec<usize>,
    refresh: Vec<(usize, Vec<u64>)>,
}

#[derive(Clone, Copy)]
pub enum EffectSource<'a> {
    Band(&'a str),
    Bond(&'a str),
    Garrison {
        record: &'a Value,
        piece: &'a Piece,
        copied_from: Option<&'a Piece>,
    },
    Item {
        piece: &'a Piece,
        holder: Option<&'a Piece>,
    },
    Persistent(&'a Value),
}

pub fn garrison_hook(event: &str) -> Option<&'static str> {
    Some(match event {
        "SERVER_GAIN" => "onGain",
        "SERVER_PREP_START" => "onPrepStart",
        "SERVER_PREP_FIN" => "onPrepEnd",
        "SERVER_CHESS_SOLD" => "onSold",
        "SERVER_PRICE" => "onPrice",
        "SERVER_REFRESH_SHOP" => "onRefresh",
        "SERVER_BATTLE_FIN" => "onBattleResult",
        _ => return None,
    })
}

impl Match {
    pub(crate) fn emit_effect(&mut self, seat: usize, hook: &'static str, ev: Value) -> Value {
        self.dispatch_effect(seat, hook, None, ev)
    }

    pub(crate) fn holding_event(
        &mut self,
        seat: usize,
        hook: &'static str,
        piece: Piece,
        ev: Value,
    ) {
        self.dispatch_effect(seat, hook, Some(piece), ev);
    }

    pub(crate) fn note_consumed_chess(&mut self, seat: usize, uids: &[u64]) {
        for (target, consumed) in &mut self.effect_dispatch.refresh {
            if *target == seat {
                consumed.extend_from_slice(uids);
            }
        }
    }

    pub(crate) fn dispatch_effect(
        &mut self,
        seat: usize,
        hook: &'static str,
        piece: Option<Piece>,
        mut ev: Value,
    ) -> Value {
        let Some(ps) = self.players.get(seat) else {
            return ev;
        };
        if !ps.alive || self.effect_dispatch.depth >= MAX_DEPTH {
            return ev;
        }
        let depth = self.effect_dispatch.depth;
        self.effect_dispatch.depth += 1;
        if let Some(piece) = &piece {
            ev["piece"] = json!(piece);
        }
        let defer = hook == "onPrepEnd";
        if defer {
            self.effect_dispatch.prep_end.push(seat);
        }
        let refresh = (hook == "onRefresh").then(|| self.refresh_pieces(seat));
        if refresh.is_some() {
            self.effect_dispatch.refresh.push((seat, Vec::new()));
        }
        if hook == "onPrice" {
            self.garrisons(seat, hook, None, &mut ev, None);
        }
        crate::builtin_meta::globals(self, seat, hook, &mut ev);
        if let Some(id) = self.players[seat].band_id.clone() {
            crate::builtin_meta::run(self, seat, hook, EffectSource::Band(&id), &mut ev);
            if crate::band_commands::command_skill(&self.gd, &self.players[seat]).is_some() {
                self.command_passive(seat, hook, &mut ev);
            }
        }
        let gd = self.gd.clone();
        // visiShip owns the only bond price hook.
        if hook == "onPrice" {
            if gd.bond_ids.iter().any(|id| id == "visiShip") {
                crate::builtin_meta::run(self, seat, hook, EffectSource::Bond("visiShip"), &mut ev);
            }
            // Equipped items and persistent effects have no onPrice hook.
            self.effect_dispatch.depth = depth;
            return ev;
        }
        for id in &gd.bond_ids {
            // Only active bonds act. Recheck after each call: nested effects can activate
            // another bond during this walk.
            if self.players[seat].bonds.get(id).is_some_and(|b| b.active) {
                crate::builtin_meta::run(self, seat, hook, EffectSource::Bond(id), &mut ev);
            }
        }
        self.garrisons(seat, hook, piece.as_ref(), &mut ev, refresh.as_deref());
        if refresh.is_some() {
            self.effect_dispatch.refresh.pop();
        }
        if crate::builtin_meta::equipped_items_listen(hook) {
            let pairs: Vec<_> = self.players[seat]
                .all_chess()
                .into_iter()
                .flat_map(|p| p.items.iter().flatten().map(|i| (p.uid, i.uid)))
                .collect();
            for (holder_uid, item_uid) in pairs {
                let Some(holder) = map_piece(&self.players[seat], holder_uid).cloned() else {
                    continue;
                };
                let Some(item) = holder.items.iter().flatten().find(|i| i.uid == item_uid) else {
                    continue;
                };
                crate::builtin_meta::run(
                    self,
                    seat,
                    hook,
                    EffectSource::Item {
                        piece: item,
                        holder: Some(&holder),
                    },
                    &mut ev,
                );
            }
        }
        for r in self.players[seat].effects.clone() {
            crate::builtin_meta::run(self, seat, hook, EffectSource::Persistent(&r), &mut ev);
        }
        if defer {
            self.effect_dispatch.prep_end.pop();
        }
        self.effect_dispatch.depth = depth;
        ev
    }

    pub fn dispatch_eliminated(&mut self, seat: usize, hook: &'static str, mut ev: Value) -> Value {
        if self.players.get(seat).is_none_or(|p| p.alive) || self.effect_dispatch.depth >= MAX_DEPTH
        {
            return ev;
        }
        self.effect_dispatch.depth += 1;
        for r in self.players[seat].effects.clone() {
            if r["key"] == "effect:builtin_gift" {
                crate::builtin_meta::run(self, seat, hook, EffectSource::Persistent(&r), &mut ev);
            }
        }
        self.effect_dispatch.depth -= 1;
        ev
    }

    fn refresh_pieces(&self, seat: usize) -> Vec<(Piece, &'static str)> {
        let ps = &self.players[seat];
        let board = ps.board_order().into_iter().map(|(_, p)| (p, "board"));
        let hand = ps.hand.iter().flatten().map(|p| (p, "hand"));
        board
            .chain(hand)
            .filter(|(p, _)| p.kind == PieceKind::Chess)
            .map(|(p, area)| (p.clone(), area))
            .collect()
    }

    fn garrisons(
        &mut self,
        seat: usize,
        hook: &str,
        piece: Option<&Piece>,
        ev: &mut Value,
        refresh: Option<&[(Piece, &str)]>,
    ) {
        match hook {
            "onGain" | "onSold" => {
                if let Some(piece) = piece.filter(|p| p.kind == PieceKind::Chess) {
                    self.run_garrisons(
                        seat,
                        hook,
                        piece,
                        if hook == "onGain" { "gained" } else { "sold" },
                        ev,
                        None,
                    );
                }
            }
            "onPrice" if ev["slot"]["kind"] == "chess" => {
                let piece = Piece {
                    uid: 0,
                    kind: PieceKind::Chess,
                    id: ev["slot"]["id"].as_str().unwrap_or_default().into(),
                    pool_copies: 0,
                    bought_round: 0,
                    meta: Default::default(),
                    items: Some(vec![]),
                    count: None,
                    owner_uid: None,
                    dir: None,
                    extra: Default::default(),
                };
                self.run_garrisons(seat, hook, &piece, "shop", ev, None);
            }
            "onPrepStart" | "onRoundStart" | "onPrepEnd" | "onRefresh" | "onBattleResult" => {
                let owned;
                let list = if let Some(refresh) = refresh {
                    refresh
                } else {
                    owned = self.refresh_pieces(seat);
                    &owned
                };
                for (p, area) in list {
                    if refresh.is_none() {
                        self.run_garrisons(seat, hook, p, area, ev, None);
                        continue;
                    }
                    let ps = &self.players[seat];
                    let current = ps.find(p.uid).and_then(|loc| match loc.area {
                        Area::Board(_) => ps.piece_at(loc).cloned().map(|p| (p, "board")),
                        Area::Hand(_) => ps.piece_at(loc).cloned().map(|p| (p, "hand")),
                        _ => None,
                    });
                    if let Some((p, area)) = current {
                        self.run_garrisons(seat, hook, &p, area, ev, None);
                    } else if self
                        .effect_dispatch
                        .refresh
                        .last()
                        .is_some_and(|(_, ids)| ids.contains(&p.uid))
                    {
                        self.run_garrisons(seat, hook, p, area, ev, None);
                    }
                }
            }
            _ => {}
        }
    }

    fn invest_repeat(&self, seat: usize) -> i32 {
        let Some(b) = self.players[seat]
            .bonds
            .get("investShip")
            .filter(|b| b.active)
        else {
            return 1;
        };
        let rec = self.gd.bond("investShip").unwrap_or(&Value::Null);
        let base = int(&rec["bb"]["count"]).filter(|&n| n > 1).unwrap_or(2);
        let threshold = array(&rec["layerMilestones"])
            .iter()
            .find_map(|r| r["layer"].as_f64().filter(|&n| n > 0.))
            .or_else(|| rec["bb"]["layer"].as_f64().filter(|&n| n > 0.))
            .unwrap_or(100.);
        base + i32::from(b.layers >= threshold)
    }

    fn run_garrisons(
        &mut self,
        seat: usize,
        hook: &str,
        piece: &Piece,
        area: &str,
        ev: &mut Value,
        trigger: Option<&str>,
    ) -> usize {
        self.run_garrisons_as(seat, hook, piece, area, ev, trigger, None)
    }

    fn run_garrisons_as(
        &mut self,
        seat: usize,
        hook: &str,
        piece: &Piece,
        area: &str,
        ev: &mut Value,
        trigger: Option<&str>,
        as_piece: Option<&Piece>,
    ) -> usize {
        let gd = self.gd.clone();
        let ids = self.players[seat]
            .chess(&gd, &piece.id)
            .map(|r| array(&r["garrisonIds"]).to_vec())
            .unwrap_or_default();
        let mut count = 0;
        for g in ids
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|id| gd.garrison(id))
        {
            let event_type = g["eventType"].as_str().unwrap_or_default();
            if let Some(trigger) = trigger {
                if trigger != event_type {
                    continue;
                }
            } else if !crate::builtin_meta::garrison_runs(g, hook)
                || area == "hand" && g["bbStr"]["conditionkey"] == "character_target_inboard"
            {
                continue;
            }
            let repeat = if hook == "onGain" {
                self.invest_repeat(seat)
            } else {
                1
            };
            let mut ran = false;
            for _ in 0..repeat {
                let owner = as_piece.unwrap_or(piece);
                ran |= crate::builtin_meta::run(
                    self,
                    seat,
                    hook,
                    EffectSource::Garrison {
                        record: g,
                        piece: owner,
                        copied_from: as_piece.map(|_| piece),
                    },
                    ev,
                );
            }
            count += usize::from(ran);
        }
        count
    }

    pub fn trigger_garrisons(&mut self, seat: usize, uid: u64, event: &str) -> usize {
        self.trigger_garrisons_as(seat, uid, event, None)
    }

    pub(crate) fn trigger_garrisons_as(
        &mut self,
        seat: usize,
        uid: u64,
        event: &str,
        as_uid: Option<u64>,
    ) -> usize {
        if event == "SERVER_PRICE" || self.effect_dispatch.depth >= MAX_DEPTH {
            return 0;
        }
        let Some(hook) = garrison_hook(event) else {
            return 0;
        };
        let ps = &self.players[seat];
        let Some(loc) = ps.find(uid) else {
            return 0;
        };
        let Some(piece) = ps
            .piece_at(loc)
            .filter(|p| p.kind == PieceKind::Chess)
            .cloned()
        else {
            return 0;
        };
        let as_piece = as_uid
            .and_then(|uid| ps.find(uid))
            .and_then(|loc| ps.piece_at(loc))
            .cloned();
        let area = match as_uid.and_then(|uid| ps.find(uid)).unwrap_or(loc).area {
            Area::Board(_) => "board",
            Area::Hand(_) => "hand",
            Area::Temp(_) => "temp",
        };
        let triggering = as_piece.as_ref().unwrap_or(&piece);
        let mut ev = match hook {
            "onGain" => json!({"piece":triggering,"kind":"chess","source":"trigger"}),
            "onSold" => json!({"piece":triggering,"gain":0}),
            "onRefresh" => json!({"slots":ps.shop.slots,"free":true,"price":0,"trigger":true}),
            _ => json!({"round":self.state.round,"trigger":true}),
        };
        self.effect_dispatch.depth += 1;
        let count = self.run_garrisons_as(
            seat,
            hook,
            &piece,
            area,
            &mut ev,
            Some(event),
            as_piece.as_ref(),
        );
        self.effect_dispatch.depth -= 1;
        count
    }

    pub(crate) fn dispatch_item_effect(
        &mut self,
        seat: usize,
        item: &Piece,
        holder: Option<&Piece>,
        hook: &'static str,
        mut ev: Value,
    ) -> Value {
        if self.effect_dispatch.depth >= MAX_DEPTH {
            return ev;
        }
        self.effect_dispatch.depth += 1;
        crate::builtin_meta::run(
            self,
            seat,
            hook,
            EffectSource::Item {
                piece: item,
                holder,
            },
            &mut ev,
        );
        self.effect_dispatch.depth -= 1;
        ev
    }
}

pub(crate) fn price_delta(ev: &mut Value, delta: f64) {
    ev["price"] = json!((ev["price"].as_f64().unwrap_or(0.) + delta).max(0.));
}

pub(crate) fn effect_is_live(mark: &Value, round: i32) -> bool {
    truthy(&mark["persistent"]) || mark["round"] == round
}

impl Match {
    pub(crate) fn roll_meta_chess(
        &mut self,
        seat: usize,
        max_tier: i32,
        tier: Option<i32>,
        bond: Option<&str>,
        filter: Option<&dyn Fn(&str) -> bool>,
    ) -> Option<String> {
        self.roll_meta_chess_options(seat, max_tier, tier, bond, filter, false, &[])
    }

    pub(crate) fn roll_meta_chess_options(
        &mut self,
        seat: usize,
        max_tier: i32,
        tier: Option<i32>,
        bond: Option<&str>,
        filter: Option<&dyn Fn(&str) -> bool>,
        ignore_counts: bool,
        exempt: &[&str],
    ) -> Option<String> {
        self.draw_meta(|m, rng| {
            m.select_chess(
                rng,
                seat,
                max_tier,
                tier,
                bond,
                filter,
                ignore_counts,
                exempt,
            )
        })
    }

    pub(crate) fn select_chess(
        &self,
        rng: &mut simcore_model::rng::Rng,
        seat: usize,
        max_tier: i32,
        tier: Option<i32>,
        bond: Option<&str>,
        filter: Option<&dyn Fn(&str) -> bool>,
        ignore_counts: bool,
        exempt: &[&str],
    ) -> Option<String> {
        let ps = &self.players[seat];
        let mut extra = crate::player::acquire::diy_entries(ps, false);
        for &id in exempt {
            if let Some(r) = ps.chess(&self.gd, id)
                && r["recruitTierExempt"] == true
                && truthy(&r["isHidden"])
                && !truthy(&r["isGolden"])
                && !truthy(&r["isDiy"])
                && !self.pool.has(id)
                && !self.chess_excluded(r)
                && !extra.iter().any(|(k, _)| k == id)
            {
                let left = self.gd.pool_copies(id);
                extra.push((
                    id.into(),
                    crate::pool::Entry {
                        tier: self.gd.tier_of(id),
                        cap: left,
                        left,
                        tier_exempt: true,
                    },
                ));
            }
        }
        let matches = |id: &str, _: &crate::pool::Entry| {
            bond.is_none_or(|b| {
                ps.chess(&self.gd, id)
                    .is_some_and(|rec| array(&rec["bonds"]).iter().any(|v| v == b))
            }) && filter.is_none_or(|f| f(id))
        };
        self.pool
            .roll(
                rng,
                &crate::pool::RollOptions {
                    max_tier,
                    tier,
                    extra: &extra,
                    filter: Some(&matches),
                    ignore_counts,
                },
            )
            .map(str::to_owned)
    }

    pub(crate) fn grant_chess(
        &mut self,
        seat: usize,
        id: &str,
        source: &str,
        golden: bool,
        require_pool: bool,
    ) -> Option<u64> {
        let ps = &self.players[seat];
        if !ps.alive {
            return None;
        }
        let id = golden
            .then(|| self.gd.golden_id_of(id))
            .flatten()
            .map_or_else(|| id.to_owned(), |g| g.into_owned());
        ps.chess(&self.gd, &id)?;
        let base = self.gd.base_id_of(&id);
        if require_pool
            && (if ps.diy_stock.has(&base) {
                ps.diy_stock.left(&base) < 1
            } else {
                self.pool.has(&base) && self.pool.left(&base) < 1
            })
        {
            return None;
        }
        self.acquire_chess(seat, &id, true, source)
    }

    pub(crate) fn set_shop_slot(
        &mut self,
        seat: usize,
        i: usize,
        kind: &str,
        id: Option<&str>,
        price: Option<f64>,
        frozen: Option<bool>,
    ) -> bool {
        let ps = &self.players[seat];
        if i >= ps.shop.slots.len() {
            return false;
        }
        let new = if let Some(id) = id {
            if kind == "item" {
                if self.gd.item(id).is_none() {
                    return false;
                }
            } else if !ps
                .chess(&self.gd, id)
                .is_some_and(|r| !self.chess_excluded(r))
            {
                return false;
            }
            let price = price.map(|p| p.trunc().max(0.)).unwrap_or_else(|| {
                if kind == "item" {
                    self.gd.item_price(id)
                } else {
                    self.gd.chess_price(id)
                }
            });
            json!({"kind":kind,"id":id,"basePrice":price,"frozen":frozen.unwrap_or(ps.shop.frozen),"sold":false})
        } else {
            Value::Null
        };
        self.players[seat].shop.slots[i] = new;
        true
    }
}
