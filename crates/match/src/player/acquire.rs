use super::{
    common::MAX_OFFER_SLOTS,
    economy::bump,
    pieces::{Area, Stow, grant_tokens_for},
};
use crate::{
    array,
    board::parse_key,
    int,
    match_state::Match,
    player_state::{Piece, PieceKind},
    pool::{Entry, RollOptions},
    truthy,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

impl crate::player_state::PlayerState {
    pub fn count_copies(&self, gd: &crate::gamedata::GameData, base: &str) -> usize {
        self.chess_locations()
            .into_iter()
            .filter(|&loc| {
                self.piece_at(loc)
                    .is_some_and(|p| !gd.is_golden(&p.id) && gd.base_id_of(&p.id) == base)
            })
            .count()
    }

    pub fn completes_chess_merge(&self, gd: &crate::gamedata::GameData, id: &str) -> bool {
        let Some(rec) = self.chess(gd, id).filter(|r| !truthy(&r["isGolden"])) else {
            return false;
        };
        let base = rec["baseId"].as_str().unwrap_or(id);
        let need = gd.merge_count(id);
        need > 1
            && gd.golden_id_of(id).is_some()
            && self.count_copies(gd, base) + 1 >= need as usize
    }
}

impl Match {
    pub fn acquire_chess(
        &mut self,
        player: usize,
        id: &str,
        from_pool: bool,
        source: &str,
    ) -> Option<u64> {
        let ps = self.players.get(player)?;
        let rec = ps.chess(&self.gd, id)?;
        if (rec["isDiy"] == true && rec["diyFor"].is_null())
            || self
                .state
                .bond_choice
                .as_ref()
                .is_some_and(|c| c.picked.is_none())
            || self.chess_excluded(rec)
        {
            return None;
        }
        let golden = rec["isGolden"] == true;
        let gd = &self.gd;
        let base = gd.base_id_of(id).into_owned();
        let mut p = self.state.new_piece(PieceKind::Chess, id);
        let ps = &mut self.players[player];
        if from_pool {
            p.pool_copies = ps.pool_of(&mut self.pool, &base).take(&base, gd.copies_in(id), true);
        }
        bump(&mut ps.round, "gainedChess", 1.);
        let uid = if !golden && ps.completes_chess_merge(gd, id) {
            self.merge_chess(player, &base, Some(p))?
        } else {
            let uid = p.uid;
            let _ = ps.stow(p, self.state.is_prep(), Stow::default());
            uid
        };
        self.recompute_player(player);
        let piece = self.players[player]
            .find(uid)
            .and_then(|loc| self.players[player].piece_at(loc))
            .cloned();
        if let Some(piece) = piece {
            self.holding_event(
                player,
                "onGain",
                piece,
                json!({"kind":"chess","source":source}),
            );
        }
        self.recompute_player(player);
        Some(uid)
    }

    pub fn merge_chess(
        &mut self,
        player: usize,
        base: &str,
        incoming: Option<Piece>,
    ) -> Option<u64> {
        let gd = &self.gd;
        let need = gd.merge_count(base);
        let golden = gd.golden_id_of(base).filter(|_| need > 1)?;
        if incoming.as_ref().is_some_and(|p| {
            p.kind != PieceKind::Chess || gd.is_golden(&p.id) || gd.base_id_of(&p.id) != base
        }) {
            return None;
        }
        let map = self.deploy_map_for(self.players.get(player)?, None);
        let ps = &mut self.players[player];
        let owned: Vec<_> = ps
            .chess_locations()
            .into_iter()
            .filter_map(|l| {
                let p = ps.piece_at(l)?;
                (!gd.is_golden(&p.id) && gd.base_id_of(&p.id) == base).then_some(p.uid)
            })
            .take(need as usize - usize::from(incoming.is_some()))
            .collect();
        if owned.len() + usize::from(incoming.is_some()) < need as usize {
            return None;
        }
        let mut consumed: Vec<_> = incoming.into_iter().collect();
        let mut tiles = Vec::new();
        for uid in owned {
            let loc = ps.find(uid)?;
            let tile = match loc.area {
                Area::Board(i) => parse_key(&ps.board[i].0),
                _ => None,
            };
            let p = ps.detach(loc)?;
            if let Some(tile) = tile {
                let equipped = p.items.as_ref().is_some_and(|items| !items.is_empty());
                tiles.push((tile, equipped, p.dir().to_owned()));
            }
            ps.remove_tokens_of(uid);
            consumed.push(p);
        }
        let tally = consumed.iter().map(|p| p.pool_copies).sum::<i32>();
        let copies = tally
            + ps.pool_of(&mut self.pool, base).take(
                base,
                (gd.golden_copies() - tally).max(0),
                true,
            );
        let mut elite = self.state.new_piece(PieceKind::Chess, golden.as_ref());
        elite.pool_copies = copies;
        carry_sell_price(&mut elite, &consumed, gd.sell_price(&golden));
        let tile = crate::board::merge_tile(&tiles, |at| {
            ps.legal(gd, &map, self.state.round, &elite, at, None)
        });
        let area = if let Some((tile, _, dir)) = tile {
            elite.dir = Some(dir.clone());
            ps.set_board(crate::board::tile_key(*tile), elite.clone());
            "board"
        } else {
            match ps
                .stow(elite.clone(), self.state.is_prep(), Stow::default())
                .ok()?
            {
                Area::Hand(_) => "hand",
                _ => "temp",
            }
        };
        for item in consumed
            .iter_mut()
            .flat_map(|p| p.items.take().into_iter().flatten())
        {
            let _ = ps.stow(item, self.state.is_prep(), Stow::default());
        }
        let consumed_uids: Vec<_> = consumed.iter().map(|p| p.uid).collect();
        self.note_consumed_chess(player, &consumed_uids);
        self.check_item_merges(player, false);
        if area == "board" {
            grant_tokens_for(&self.gd, &mut self.state, &mut self.players[player], &elite);
        }
        bump(&mut self.players[player].stats, "merges", 1.);
        if self.push_reward_offer(player, "merge", None, None, None, None) {
            self.mark_promotion_offer(player);
        }
        let uid = elite.uid;
        self.holding_event(
            player,
            "onMerge",
            elite,
            json!({"kind":"chess","baseId":base,
            "consumed":consumed_uids,"area":area}),
        );
        Some(uid)
    }
}

// The elite keeps the best sell price among the merged copies, at least the table's.
fn carry_sell_price(elite: &mut Piece, copies: &[Piece], table: f64) {
    let mut best = table;
    let mut picked = None;
    for p in copies {
        if let Some(n) = p
            .meta
            .get("sellPrice")
            .and_then(Value::as_f64)
            .filter(|&n| n > best)
        {
            best = n;
            picked = Some(p);
        }
    }
    if let Some(p) = picked {
        elite.meta.insert("sellPrice".into(), json!(best.trunc()));
        if let Some(v) = p.meta.get("sellBonus").filter(|v| v.is_number()) {
            elite.meta.insert("sellBonus".into(), v.clone());
        }
        if p.meta.get("sellFixed").is_some_and(crate::truthy) {
            elite.meta.insert("sellFixed".into(), json!(true));
        }
    }
}

impl Match {
    pub fn promote(&mut self, player: usize, uid: u64) -> bool {
        let ps = &mut self.players[player];
        let Some(loc) = ps.find(uid) else {
            return false;
        };
        let piece = ps.piece_at(loc).unwrap();
        if piece.kind != PieceKind::Chess || self.gd.is_golden(&piece.id) {
            return false;
        }
        let Some(golden) = self.gd.golden_id_of(&piece.id).map(|s| s.into_owned()) else {
            return false;
        };
        let base = self.gd.base_id_of(&piece.id).into_owned();
        let extra = (self.gd.golden_copies() - piece.pool_copies).max(0);
        let taken = ps.pool_of(&mut self.pool, &base).take(&base, extra, true);
        let piece = ps.piece_at_mut(loc).unwrap();
        piece.pool_copies += taken;
        piece.id = golden;
        let piece = piece.clone();
        self.recompute_player(player);
        if self.players[player].board.iter().any(|(_, p)| p.uid == uid) {
            grant_tokens_for(&self.gd, &mut self.state, &mut self.players[player], &piece);
        }
        true
    }

    pub fn transform_chess(&mut self, player: usize, uid: u64, id: &str) -> Option<u64> {
        let ps = &self.players[player];
        let loc = ps.find(uid)?;
        if ps.piece_at(loc)?.kind != PieceKind::Chess
            || self.chess_excluded(ps.chess(&self.gd, id)?)
        {
            return None;
        }
        let ps = &mut self.players[player];
        let mut old = ps.detach(loc)?;
        ps.remove_tokens_of(uid);
        ps.return_copies(&self.gd, &mut self.pool, &mut old);
        for item in old.items.into_iter().flatten() {
            let _ = ps.stow(item, self.state.is_prep(), Stow::default());
        }
        self.check_item_merges(player, false);
        let gained = self.acquire_chess(player, id, true, "transform");
        self.recompute_player(player);
        gained
    }

    pub fn push_reward_offer(
        &mut self,
        player: usize,
        source: &str,
        tier: Option<i32>,
        ids: Option<&[String]>,
        label: Option<&str>,
        picks: Option<i32>,
    ) -> bool {
        let ro = self.gd.reward_offer();
        let ps = &self.players[player];
        let t = tier.unwrap_or_else(|| {
            (ps.shop.level + int(&ro["tierOffset"]).unwrap_or(0))
                .min(int(&ro["maxTier"]).unwrap_or(0))
        });
        let mut list = Vec::new();
        if let Some(ids) = ids {
            for id in ids {
                if !list.contains(id)
                    && ps
                        .chess(&self.gd, id)
                        .is_some_and(|r| !self.chess_excluded(r))
                {
                    list.push(id.clone());
                }
            }
        } else {
            let extra = diy_entries(ps, false);
            for _ in 0..int(&ro["count"]).unwrap_or(0) {
                for tier in (1..=t).rev() {
                    let not_listed = |id: &str, _: &_| !list.iter().any(|s| s == id);
                    let opts = RollOptions {
                        tier: Some(tier),
                        filter: Some(&not_listed),
                        extra: &extra,
                        ..Default::default()
                    };
                    if let Some(id) = self.pool.roll(&mut self.rng.shop, &opts).map(str::to_owned) {
                        list.push(id);
                        break;
                    }
                }
            }
        }
        self.push_offer(
            player,
            &list,
            "chess",
            source,
            t.into(),
            label,
            picks,
            &ro["price"],
        )
    }

    /// The promotion reward just queued lapses at the end of the prep the player can still act in: this one if
    /// not ready yet, otherwise the next (the same due rule as the temporary bench, `temp_due_now`).
    pub(crate) fn mark_promotion_offer(&mut self, player: usize) {
        let prep = self.state.is_prep();
        let ps = &mut self.players[player];
        let due = ps.preps_ended + i32::from(prep && ps.ready);
        if let Some(offer) = ps.offers.last_mut() {
            offer["due"] = json!(due);
        }
    }

    pub fn push_item_offer(
        &mut self,
        player: usize,
        ids: &[String],
        source: &str,
        tier: Option<i32>,
        label: Option<&str>,
        picks: Option<i32>,
    ) -> bool {
        let mut list = Vec::new();
        for id in ids {
            if !list.contains(id) && self.gd.item(id).is_some() && self.can_gain_item(id) {
                list.push(id.clone());
            }
        }
        self.push_offer(player, &list, "item", source, tier, label, picks, &json!(0))
    }

    fn push_offer(
        &mut self,
        player: usize,
        ids: &[String],
        kind: &str,
        source: &str,
        tier: Option<i32>,
        label: Option<&str>,
        picks: Option<i32>,
        price: &Value,
    ) -> bool {
        let slots: Vec<_> = ids
            .iter()
            .take(MAX_OFFER_SLOTS as usize)
            .map(|id| json!({"kind":kind,"id":id,"price":price,"sold":false}))
            .collect();
        if slots.is_empty() {
            return false;
        }
        let mut offer = json!({"tier":tier,"source":source,"label":label.filter(|s| !s.is_empty()),"slots":slots});
        if let Some(picks) = picks.filter(|p| *p > 1) {
            offer["picks"] = json!(picks.min(slots.len() as i32));
        }
        self.enqueue_offer(player, offer);
        true
    }

    /// Queue a reward, rolled here or read from outside. Every queued reward lapses, unpicked, at the end of the
    /// preparation in which the player can still act: this one before pressing ready, else the next. The promotion
    /// reward follows the same rule (`mark_promotion_offer`).
    pub fn enqueue_offer(&mut self, player: usize, mut offer: Value) {
        {
            let ps = &self.players[player];
            offer["due"] = json!(ps.preps_ended + i32::from(self.state.is_prep() && ps.ready));
        }
        self.players[player].offers.push(offer);
    }

    pub(super) fn item_upgrade(&self, id: &str) -> Option<&str> {
        let rec = self.gd.item(id)?;
        if truthy(&rec["isGolden"]) {
            return None;
        }
        rec["upgradeChessId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or(rec["goldenId"].as_str())
            .filter(|g| self.gd.item(g).is_some())
    }

    pub(crate) fn item_merge_need(&self, id: &str) -> Option<usize> {
        let rec = self.gd.item(id)?;
        let n = int(&rec["upgradeNum"]).unwrap_or_else(|| self.gd.item_merge_count());
        (rec["itemType"] == "EQUIP"
            && truthy(&rec["mergeable"])
            && (2..100).contains(&n)
            && self.item_upgrade(id).is_some())
        .then_some(n as usize)
    }

    /// Expand an item into its unmerged components.
    pub fn item_parts(&self, id: &str) -> BTreeMap<String, usize> {
        let recipe = if let Some(pair) = self.gd.fused_from(id) {
            pair.iter().map(|from| (from, 1)).collect()
        } else {
            let mut sources = self.gd.items().filter(|(from, _)| self.item_upgrade(from) == Some(id));
            let merged = sources.find_map(|(from, _)| Some(vec![(from, self.item_merge_need(from)?)]));
            let Some(merged) = merged else {
                return [(id.to_owned(), 1)].into();
            };
            merged
        };
        let mut parts = BTreeMap::new();
        for (from, copies) in recipe {
            for (part, n) in self.item_parts(from) {
                *parts.entry(part).or_default() += n * copies;
            }
        }
        parts
    }

    pub(crate) fn item_locations(&self, player: usize, id: &str) -> Vec<u64> {
        let ps = &self.players[player];
        ps.temp
            .iter()
            .chain(&ps.hand)
            .flatten()
            .filter(|p| p.kind == PieceKind::Item)
            .chain(
                ps.all_chess()
                    .into_iter()
                    .flat_map(|p| p.items.iter().flatten()),
            )
            .filter(|p| p.id == id && !p.merge_deferred())
            .map(|p| p.uid)
            .collect()
    }

    pub fn completes_item_merge(&self, player: usize, id: &str) -> bool {
        self.item_merge_need(id)
            .is_some_and(|n| self.item_locations(player, id).len() + 1 >= n)
    }

    /// Work out the pools anew from the operators that the seats hold and the copies that each took.
    pub fn recount_pools(&mut self) {
        self.pool.refill();
        for ps in &mut self.players {
            ps.diy_stock.refill();
            let held = |p: &&Piece| (self.gd.base_id_of(&p.id).into_owned(), p.pool_copies);
            for (base, copies) in ps.all_chess().iter().map(held).collect::<Vec<_>>() {
                ps.pool_of(&mut self.pool, &base).take(&base, copies, true);
            }
        }
    }

    pub fn eventful_draws(&self, player: usize, operators: usize) -> BTreeSet<String> {
        let (ps, gd) = (&self.players[player], &self.gd);
        let chess = ps.all_chess().into_iter().filter(|p| !gd.is_golden(&p.id));
        let mut ids: BTreeSet<String> = chess
            .map(|p| gd.base_id_of(&p.id).into_owned())
            .filter(|id| {
                let need = gd.merge_count(id);
                need > 1 && gd.golden_id_of(id).is_some() && ps.count_copies(gd, id) + operators >= need as usize
            })
            .collect();
        if operators > 0 {
            let acts = |rec: &Value| {
                let mut garrisons = array(&rec["garrisonIds"]).iter().filter_map(|id| gd.garrison(id.as_str()?));
                garrisons.any(|g| g["eventType"] == "SERVER_GAIN")
            };
            let stock = self.pool.entries().map(|(id, _)| id.clone());
            let stock = stock.chain(diy_entries(ps, false).into_iter().map(|(id, _)| id));
            ids.extend(stock.filter(|id| ps.chess(gd, id).is_some_and(acts)));
        }
        let worn = ps.all_chess().into_iter().flat_map(|p| p.items.iter().flatten());
        for item in ps.item_cards().chain(worn) {
            if self.completes_item_merge(player, &item.id) {
                ids.insert(item.id.clone());
            }
            if let Some(with) = gd.item(&item.id).and_then(|rec| rec["fuseWith"].as_str())
                && self.item_fusion_partner(player, with, None).is_some()
            {
                ids.insert(with.into());
            }
        }
        ids
    }

    pub fn new_parts(&self, player: usize, base: &Match) -> BTreeSet<String> {
        let ps = &self.players[player];
        let old = &base.players[player];
        let chess = ps.all_chess();
        let worn = chess.iter().flat_map(|p| p.items.iter().flatten());
        let items = ps.item_cards().chain(worn).filter(|p| old.find(p.uid).is_none());
        let items = items.flat_map(|p| self.item_parts(&p.id).into_keys());
        let operators = chess.iter().filter(|p| old.find(p.uid).is_none());
        operators.map(|p| self.gd.base_id_of(&p.id).into_owned()).chain(items).collect()
    }

    pub(crate) fn owned_stock(&self) -> Vec<Value> {
        self.players
            .iter()
            .flat_map(|p| {
                p.board
                    .iter()
                    .map(|(_, p)| p)
                    .chain(p.hand.iter().chain(&p.temp).flatten())
            })
            .filter(|p| {
                p.kind == PieceKind::Item || p.items.as_ref().is_some_and(|items| !items.is_empty())
            })
            .map(|p| json!(p))
            .collect()
    }

    pub fn item_left(&self, id: &str) -> Option<i32> {
        self.item_pool
            .left(id, &self.owned_stock().iter().collect::<Vec<_>>())
    }

    pub fn can_gain_item(&self, id: &str) -> bool {
        self.item_left(id)
            .is_none_or(|left| left >= self.item_pool.need(id))
    }

    pub fn acquire_item(&mut self, player: usize, id: &str, opts: ItemGain<'_>) -> Option<u64> {
        let rec = self.gd.item(id)?;
        let deferred = opts.defer_merge || self.effect_dispatch.prep_end.contains(&player);
        let unlimited = !opts.require_pool && self.gd.is_unlimited_gift_item(id);
        if !unlimited && !opts.displayed && !self.can_gain_item(id) {
            return None;
        }
        let mut piece = self.state.new_piece(PieceKind::Item, id);
        if deferred {
            piece.extra.insert("deferMerge".into(), json!(true));
            if rec["canFuse"] == true {
                piece.extra.insert("pendingFusion".into(), json!(true));
            }
        }
        let fusion = (!deferred)
            .then(|| self.item_fusion_partner(player, id, None))
            .flatten();
        if fusion.is_none() {
            if !deferred && self.completes_item_merge(player, id) {
                piece = self.merge_item(player, id, Some(piece))?;
            } else {
                let _ =
                    self.players[player].stow(piece.clone(), self.state.is_prep(), Stow::default());
            }
        }
        if let Some((uid, result)) = fusion {
            piece = self.fuse_item(player, piece, uid, &result, false)?;
        }
        self.recompute_player(player);
        if !opts.silent {
            self.holding_event(
                player,
                "onGain",
                piece.clone(),
                json!({"kind":"item","source":opts.source}),
            );
        }
        Some(piece.uid)
    }

    fn item_fusion_partner(
        &self,
        player: usize,
        id: &str,
        exclude: Option<u64>,
    ) -> Option<(u64, String)> {
        let rec = self.gd.item(id).filter(|r| r["canFuse"] == true)?;
        let result = rec["fuseResult"].as_str()?;
        if self.gd.item(result)?["itemType"] != "EQUIP" || !self.can_gain_item(result) {
            return None;
        }
        let uid = self
            .item_locations(player, rec["fuseWith"].as_str()?)
            .into_iter()
            .find(|&uid| Some(uid) != exclude)?;
        Some((uid, result.into()))
    }

    fn fuse_item(
        &mut self,
        player: usize,
        incoming: Piece,
        partner: u64,
        result: &str,
        owned: bool,
    ) -> Option<Piece> {
        let ps = &mut self.players[player];
        ps.find(partner)?;
        if owned {
            let loc = ps.find(incoming.uid)?;
            ps.detach(loc)?;
        }
        let partner = ps.find(partner).and_then(|l| ps.detach(l))?;
        let piece = self.state.new_piece(PieceKind::Item, result);
        let _ = ps.stow(piece.clone(), self.state.is_prep(), Stow::default());
        bump(&mut self.players[player].stats, "itemMerges", 1.);
        self.holding_event(
            player,
            "onMerge",
            piece.clone(),
            json!({"kind":"item","itemId":incoming.id,"consumed":[incoming.uid,partner.uid]}),
        );
        Some(piece)
    }

    pub(crate) fn merge_item(
        &mut self,
        player: usize,
        id: &str,
        incoming: Option<Piece>,
    ) -> Option<Piece> {
        let need = self.item_merge_need(id)?;
        let golden = self.item_upgrade(id)?.to_owned();
        let mut consumed: Vec<_> = incoming.iter().map(|p| p.uid).collect();
        let owned: Vec<_> = self
            .item_locations(player, id)
            .into_iter()
            .take(need - consumed.len())
            .collect();
        if consumed.len() + owned.len() < need {
            return None;
        }
        let ps = &mut self.players[player];
        for uid in owned {
            ps.find(uid).and_then(|l| ps.detach(l))?;
            consumed.push(uid);
        }
        let piece = self.state.new_piece(PieceKind::Item, golden);
        let _ = ps.stow(piece.clone(), self.state.is_prep(), Stow::default());
        bump(&mut ps.stats, "itemMerges", 1.);
        self.holding_event(
            player,
            "onMerge",
            piece.clone(),
            json!({"kind":"item","itemId":id,"consumed":consumed}),
        );
        Some(piece)
    }

    fn clear_deferred_item_marks(&mut self, player: usize) {
        let ps = &mut self.players[player];
        for piece in ps
            .hand
            .iter_mut()
            .chain(&mut ps.temp)
            .flatten()
            .chain(ps.board.iter_mut().map(|(_, p)| p))
        {
            if piece.kind == PieceKind::Item {
                piece.extra.shift_remove("deferMerge");
            }
            for item in piece.items.iter_mut().flatten() {
                item.extra.shift_remove("deferMerge");
            }
        }
    }

    fn fuse_pending(&mut self, player: usize) -> bool {
        let ps = &self.players[player];
        let pending: Vec<_> = ps
            .temp
            .iter()
            .chain(&ps.hand)
            .flatten()
            .filter(|p| p.kind == PieceKind::Item)
            .chain(
                ps.all_chess()
                    .into_iter()
                    .flat_map(|p| p.items.iter().flatten()),
            )
            .filter(|p| {
                p.extra.get("pendingFusion").is_some_and(truthy) && !p.merge_deferred()
            })
            .cloned()
            .collect();
        for piece in pending {
            if let Some((uid, result)) =
                self.item_fusion_partner(player, &piece.id, Some(piece.uid))
            {
                return self.fuse_item(player, piece, uid, &result, true).is_some();
            }
            if !self.gd.item(&piece.id).is_some_and(|rec| {
                rec["canFuse"] == true
                    && rec["fuseWith"].is_string()
                    && rec["fuseResult"]
                        .as_str()
                        .and_then(|id| self.gd.item(id))
                        .is_some_and(|r| r["itemType"] == "EQUIP")
            }) {
                let ps = &mut self.players[player];
                if let Some(loc) = ps.find(piece.uid) {
                    ps.piece_at_mut(loc)
                        .unwrap()
                        .extra
                        .shift_remove("pendingFusion");
                }
            }
        }
        false
    }

    pub fn check_item_merges(&mut self, player: usize, release_deferred: bool) {
        if release_deferred {
            self.clear_deferred_item_marks(player);
        }
        let ps = &self.players[player];
        let limit = ps.hand.len()
            + ps.temp.len()
            + ps.all_chess()
                .iter()
                .map(|p| p.items.as_ref().map_or(0, Vec::len))
                .sum::<usize>();
        for _ in 0..limit {
            if self.fuse_pending(player) {
                continue;
            }
            let ps = &self.players[player];
            let mut counts = serde_json::Map::new();
            for p in ps.item_cards().chain(
                ps.all_chess()
                    .into_iter()
                    .flat_map(|p| p.items.iter().flatten()),
            ) {
                if !p.merge_deferred() && self.item_merge_need(&p.id).is_some() {
                    bump(&mut counts, &p.id, 1.);
                }
            }
            let next = counts
                .iter()
                .find(|(id, n)| {
                    self.item_merge_need(id)
                        .is_some_and(|need| n.as_f64().unwrap_or(0.) >= need as f64)
                })
                .map(|(id, _)| id.clone());
            if next
                .and_then(|id| self.merge_item(player, &id, None))
                .is_none()
            {
                break;
            }
        }
    }
}

pub struct ItemGain<'a> {
    pub source: &'a str,
    pub silent: bool,
    pub defer_merge: bool,
    pub require_pool: bool,
    pub displayed: bool,
}
impl Default for ItemGain<'_> {
    fn default() -> Self {
        Self {
            source: "grant",
            silent: false,
            defer_merge: false,
            require_pool: true,
            displayed: false,
        }
    }
}

pub(crate) fn diy_entries(
    ps: &crate::player_state::PlayerState,
    shop: bool,
) -> Vec<(String, Entry)> {
    let entries = if shop {
        ps.diy_roll_entries()
    } else {
        ps.diy_stock_entries()
    };
    entries
        .into_iter()
        .flatten()
        .map(|(id, e)| {
            (
                id.clone(),
                Entry {
                    cap: e.cap,
                    left: e.left,
                    tier: e.tier,
                    tier_exempt: false,
                },
            )
        })
        .collect()
}
