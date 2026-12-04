use super::{
    common::MAX_OFFER_SLOTS,
    economy::bump,
    pieces::{Area, Location, Stow, grant_tokens_for},
};
use crate::{
    board::parse_key,
    int, map_piece,
    match_state::Match,
    player_state::{Piece, PieceKind},
    pool::{Entry, RollOptions},
    truthy,
};
use serde_json::{Value, json};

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
    pub(crate) fn acquirable_chess(&self, seat: usize, id: &str) -> Option<&Value> {
        let rec = self.players.get(seat)?.chess(&self.gd, id)?;
        (!(rec["isDiy"] == true && rec["diyFor"].is_null())
            && !self
                .state
                .bond_choice
                .as_ref()
                .is_some_and(|c| c.picked.is_none())
            && !self.chess_excluded(rec))
        .then_some(rec)
    }
    pub fn acquire_chess(
        &mut self,
        player: usize,
        id: &str,
        from_pool: bool,
        to_temp: bool,
        source: &str,
        silent: bool,
    ) -> Option<u64> {
        let rec = self.acquirable_chess(player, id)?;
        let golden = rec["isGolden"] == true;
        let trait_gain = rec["charId"]
            .as_str()
            .is_some_and(|id| crate::operator_traits::has_trait_for(&self.gd, id));
        let gd = &self.gd;
        let base = gd.base_id_of(id).into_owned();
        let mut p = self.state.new_piece(PieceKind::Chess, id);
        let ps = &mut self.players[player];
        if from_pool {
            p.pool_copies = ps.pool_of(&mut self.pool, &base).take(
                &base,
                if golden { gd.golden_copies() } else { 1 },
                true,
            );
        }
        bump(&mut ps.round, "gainedChess", 1.);
        let incoming = trait_gain.then(|| p.clone());
        let uid = if !golden && ps.completes_chess_merge(gd, id) {
            self.merge_chess(player, &base, Some(p))?
        } else {
            let uid = p.uid;
            let _ = ps.stow(
                gd,
                p,
                self.state.is_prep(),
                Stow {
                    to_temp,
                    ..Stow::default()
                },
            );
            uid
        };
        self.recompute_player(player);
        if let Some(p) = incoming {
            self.holding_event(
                player,
                "onTraitGain",
                p,
                json!({"kind":"chess","source":source}),
            );
        }
        let piece = self.players[player]
            .find(uid)
            .and_then(|loc| self.players[player].piece_at(loc))
            .cloned();
        if let Some(piece) = piece.filter(|_| !silent) {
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
                tiles.push((tile, p.dir().to_owned()));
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
        let area = if let Some((tile, dir)) = tile {
            elite.dir = Some(dir.clone());
            ps.set_board(crate::board::tile_key(*tile), elite.clone());
            "board"
        } else {
            match ps
                .stow(gd, elite.clone(), self.state.is_prep(), Stow::default())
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
            let _ = ps.stow(gd, item, self.state.is_prep(), Stow::default());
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
            let _ = ps.stow(&self.gd, item, self.state.is_prep(), Stow::default());
        }
        self.check_item_merges(player, false);
        let gained = self.acquire_chess(player, id, true, false, "transform", false);
        self.recompute_player(player);
        gained
    }

    pub fn upgrade_item(&mut self, player: usize, uid: u64) -> bool {
        let ps = &self.players[player];
        let Some(loc) = ps.find(uid) else {
            return false;
        };
        let piece = ps.piece_at(loc).unwrap();
        if self.item_left(&piece.id).is_some_and(|n| n < 1) {
            return false;
        }
        let Some(golden) = self.item_upgrade(&piece.id).map(str::to_owned) else {
            return false;
        };
        self.players[player].piece_at_mut(loc).unwrap().id = golden;
        self.recompute_player(player);
        true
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
                    let filter = |id: &str, _: &_| !list.iter().any(|s| s == id);
                    let opts = RollOptions {
                        tier: Some(tier),
                        filter: Some(&filter),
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

    /// 「晋级的特殊奖励无法被刷新、冻结，也不会保留至下一回合」 (activity_table autoChessData.gameTipsList): the promotion
    /// reward just queued lapses at the end of the prep the player can still act in — this one if it is not ready
    /// yet, otherwise the next (the same due rule as the temporary bench, `temp_due_now`).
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
        self.players[player].offers.push(offer);
        true
    }

    fn item_upgrade(&self, id: &str) -> Option<&str> {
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

    fn item_merge_need(&self, id: &str) -> Option<usize> {
        let rec = self.gd.item(id)?;
        let n = int(&rec["upgradeNum"]).unwrap_or_else(|| self.gd.item_merge_count());
        (rec["itemType"] == "EQUIP"
            && truthy(&rec["mergeable"])
            && (2..100).contains(&n)
            && self.item_upgrade(id).is_some())
        .then_some(n as usize)
    }

    fn item_locations(&self, player: usize, id: &str) -> Vec<u64> {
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
            .filter(|p| p.id == id)
            .map(|p| p.uid)
            .collect()
    }

    pub fn completes_item_merge(&self, player: usize, id: &str) -> bool {
        self.item_merge_need(id)
            .is_some_and(|n| self.item_locations(player, id).len() + 1 >= n)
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
        let left = self.item_left(id);
        let need = self.item_pool.need(id);
        if !unlimited && !opts.displayed && left.is_some_and(|n| n < need) {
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
                let _ = self.players[player].stow(
                    &self.gd,
                    piece.clone(),
                    self.state.is_prep(),
                    Stow {
                        to_temp: opts.to_temp,
                        ..Default::default()
                    },
                );
            }
        }
        if opts.displayed
            && !unlimited
            && let Some(left) = left
        {
            self.item_pool.owe(id, need - left);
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
            .find(|&uid| {
                Some(uid) != exclude
                    && map_piece(&self.players[player], uid)
                        .is_some_and(|p| !p.extra.get("deferMerge").is_some_and(truthy))
            })?;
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
        let partner_loc = ps.find(partner)?;
        let holder_of = |ps: &crate::player_state::PlayerState, loc: Location| {
            loc.item_index
                .and_then(|_| {
                    ps.piece_at(Location {
                        item_index: None,
                        ..loc
                    })
                })
                .cloned()
        };
        let holder = holder_of(ps, partner_loc);
        let mut incoming_holder = None;
        if owned {
            let loc = ps.find(incoming.uid)?;
            incoming_holder = holder_of(ps, loc);
            ps.detach(loc)?;
        }
        let partner = ps.find(partner).and_then(|l| ps.detach(l))?;
        let piece = self.state.new_piece(PieceKind::Item, result);
        let _ = ps.stow(
            &self.gd,
            piece.clone(),
            self.state.is_prep(),
            Stow::default(),
        );
        self.release_item_stock(&incoming);
        self.release_item_stock(&partner);
        self.item_destroy_event(player, &incoming, incoming_holder.as_ref(), "fuse");
        self.item_destroy_event(player, &partner, holder.as_ref(), "fuse");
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
        let _ = ps.stow(
            &self.gd,
            piece.clone(),
            self.state.is_prep(),
            Stow::default(),
        );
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
                p.extra.get("pendingFusion").is_some_and(truthy)
                    && !p.extra.get("deferMerge").is_some_and(truthy)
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
                if self.item_merge_need(&p.id).is_some() {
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
    pub to_temp: bool,
    pub silent: bool,
    pub defer_merge: bool,
    pub require_pool: bool,
    pub displayed: bool,
}
impl Default for ItemGain<'_> {
    fn default() -> Self {
        Self {
            source: "grant",
            to_temp: false,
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
