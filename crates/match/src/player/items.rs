use super::{
    common::TEMP_SIZE,
    economy::{BAD_TARGET, HAND_FULL, bump},
    pieces::{Area, Stow},
    placement::{MoveError, MoveResult},
};
use crate::{
    array, board, int, map_piece,
    match_state::Match,
    player_state::{Piece, PieceKind},
    truthy,
};
use serde_json::{Value, json};
use simcore_model::grid::{Tile, rotate_offset};

pub(crate) fn item_forbids_diy(rec: &Value) -> bool {
    rec["noDiy"] == true
        || ["desc", "descRaw"].into_iter().any(|k| {
            rec[k].as_str().is_some_and(|s| {
                s.contains("无法装备给自编干员") || s.contains("无法装备给自选干员")
            })
        })
}

pub(crate) fn chess_is_diy(rec: &Value) -> bool {
    rec["isDiy"] == true || rec["diyFor"].is_string()
}

impl Match {
    pub(crate) fn release_item_stock(&mut self, item: &Piece) -> i32 {
        if item.kind != PieceKind::Item {
            return 0;
        }
        self.item_pool
            .repay(&item.id, self.item_pool.need(&item.id))
    }

    pub(crate) fn item_destroy_event(
        &mut self,
        seat: usize,
        item: &Piece,
        holder: Option<&Piece>,
        reason: &str,
    ) {
        self.dispatch_item_effect(
            seat,
            item,
            holder,
            "onDestroy",
            json!({"item":item,"holder":holder,"reason":reason}),
        );
    }

    fn is_morph(&self, item: &Piece) -> bool {
        self.gd
            .item(&item.id)
            .is_some_and(|r| truthy(&r["canGiveBond"]))
    }

    fn take_replaced(
        &mut self,
        seat: usize,
        target: u64,
        replace: Option<u64>,
        incoming: &Piece,
    ) -> Option<(usize, Piece)> {
        let ps = &self.players[seat];
        let loc = ps.find(target)?;
        let holder = ps.piece_at(loc)?;
        let items = holder.items.as_ref()?;
        let plus = self.state.rules["morphPairing"] == "plus";
        if plus && self.is_morph(incoming) {
            return None;
        }
        let cap = self.gd.equip_slots(&holder.id).max(1) as usize;
        let candidates: Vec<_> = items
            .iter()
            .enumerate()
            .filter(|(_, p)| !plus || !self.is_morph(p))
            .collect();
        if candidates.len() < cap {
            return None;
        }
        let idx = candidates
            .iter()
            .find(|(_, p)| Some(p.uid) == replace)
            .or_else(|| candidates.first())?
            .0;
        let piece = self.players[seat]
            .piece_at_mut(loc)?
            .items
            .as_mut()?
            .remove(idx);
        Some((idx, piece))
    }

    fn attach(&mut self, seat: usize, uid: u64, item: Piece, mut replace: Option<u64>) -> bool {
        while let Some((_, old)) = self.take_replaced(seat, uid, replace, &item) {
            let holder = map_piece(&self.players[seat], uid).cloned();
            replace = None;
            self.item_destroy_event(seat, &old, holder.as_ref(), "replace");
            self.release_item_stock(&old);
        }
        let ps = &mut self.players[seat];
        let Some(loc) = ps.find(uid) else {
            return false;
        };
        ps.piece_at_mut(loc)
            .unwrap()
            .items
            .get_or_insert_with(Vec::new)
            .push(item);
        true
    }

    pub(crate) fn equip_direct(&mut self, seat: usize, item: u64, uid: u64) -> bool {
        let ps = &mut self.players[seat];
        let Some(il) = ps.find(item).filter(|l| l.item_index.is_none()) else {
            return false;
        };
        if !ps.piece_at(il).is_some_and(|p| p.kind == PieceKind::Item)
            || !map_piece(ps, uid).is_some_and(|p| p.kind == PieceKind::Chess)
        {
            return false;
        }
        let piece = ps.detach(il).unwrap();
        let attached = self.attach(seat, uid, piece, None);
        self.check_item_merges(seat, false);
        self.recompute_player(seat);
        attached
    }

    pub fn equip(
        &mut self,
        seat: usize,
        item_uid: u64,
        target_uid: u64,
        replace: Option<u64>,
    ) -> MoveResult {
        self.apply_equip(seat, item_uid, target_uid, replace)
    }

    /// Core rule checks of `equip` that do not depend on slot capacity or running the item's effect.
    fn equip_check_base(
        &self,
        seat: usize,
        item_uid: u64,
        target_uid: u64,
        replace: Option<u64>,
    ) -> MoveResult {
        self.gate(seat)?;
        let ps = &self.players[seat];
        let il = ps
            .find(item_uid)
            .filter(|l| l.item_index.is_none() && !matches!(l.area, Area::Board(_)))
            .ok_or(BAD_TARGET)?;
        let item = ps
            .piece_at(il)
            .filter(|p| p.kind == PieceKind::Item)
            .ok_or(BAD_TARGET)?;
        let rec = self
            .gd
            .item(&item.id)
            .filter(|r| r["itemType"] == "EQUIP")
            .ok_or(MoveError("BAD_TARGET", Some("not equipment")))?;
        let tl = ps.find(target_uid).ok_or(BAD_TARGET)?;
        let target = ps
            .piece_at(tl)
            .filter(|p| p.kind == PieceKind::Chess)
            .ok_or(BAD_TARGET)?;
        if self.gd.config()["version"]["rules"]["benchEquip"] == false
            && !matches!(tl.area, Area::Board(_))
        {
            return Err(BAD_TARGET);
        }
        if item_forbids_diy(rec) && ps.chess(&self.gd, &target.id).is_some_and(chess_is_diy) {
            return Err(MoveError("BAD_TARGET", Some("diy")));
        }
        if replace.is_some_and(|uid| !target.items.iter().flatten().any(|p| p.uid == uid)) {
            return Err(MoveError(
                "BAD_TARGET",
                Some("replace: not equipped on the target"),
            ));
        }
        let plus = self.state.rules["morphPairing"] == "plus";
        if plus && self.is_morph(item) && target.items.iter().flatten().any(|i| self.is_morph(i)) {
            return Err(MoveError("BAD_TARGET", Some("morph already equipped")));
        }
        if rec["kind"]
            .as_str()
            .is_some_and(|k| k.starts_with("consume_on_equip"))
            && self
                .meta_registry
                .get(&self.item_handler_key(&item.id))
                .is_none()
            && !crate::builtin_meta::has_item_handler(&self.gd, &item.id)
        {
            return Err(MoveError("BAD_TARGET", Some("effect not available")));
        }
        Ok(())
    }

    /// Whether a consumable item may still be equipped onto a target with no free equipment slot
    /// (only target-bound upgrade items or all-full triple completions may replace).
    fn full_slot_consumable_allowed(&self, seat: usize, item: &Piece, target: &Piece) -> bool {
        let keys = crate::builtin_meta::item_handler_keys(&self.gd, &item.id);
        let has = |list: &[&str]| keys.iter().any(|k| list.contains(k));
        if has(&["use_equip_upgrade_char", "equip_round_start_upgrade_char"]) {
            return true;
        }
        if has(&["use_equip_reward_same_tier", "use_equip_reward_char_chess"]) {
            if self.gd.is_golden(&target.id) {
                return false;
            }
            let ps = &self.players[seat];
            let base = self.gd.base_id_of(&target.id);
            let mut same_count = 0usize;
            let mut any_other_free = false;
            for p in ps.all_chess() {
                if !self.gd.is_golden(&p.id) && self.gd.base_id_of(&p.id) == base {
                    same_count += 1;
                    if p.uid != target.uid
                        && self.has_free_equip_slot(p, item)
                        && self.equip_check_base(seat, item.uid, p.uid, None).is_ok()
                    {
                        any_other_free = true;
                    }
                }
            }
            return same_count >= 2 && !any_other_free;
        }
        false
    }

    /// The rule checks of `equip` that do not depend on running the item's effect,
    /// including the full-slot guard for consumable equipment.
    pub(crate) fn equip_check(
        &self,
        seat: usize,
        item_uid: u64,
        target_uid: u64,
        replace: Option<u64>,
    ) -> MoveResult {
        self.equip_check_base(seat, item_uid, target_uid, replace)?;
        let ps = &self.players[seat];
        let (Some(item), Some(target)) = (map_piece(ps, item_uid), map_piece(ps, target_uid))
        else {
            return Err(BAD_TARGET);
        };
        let consume = self
            .gd
            .item(&item.id)
            .and_then(|r| r["kind"].as_str())
            .is_some_and(|k| k.starts_with("consume_on_equip"));
        if consume
            && !self.has_free_equip_slot(target, item)
            && !self.full_slot_consumable_allowed(seat, item, target)
        {
            return Err(MoveError("BAD_TARGET", Some("equip slots full")));
        }
        Ok(())
    }

    /// Whether `target` has a free equipment slot for `incoming` (respecting `morphPairing == "plus"`).
    pub(crate) fn has_free_equip_slot(&self, target: &Piece, incoming: &Piece) -> bool {
        let plus = self.state.rules["morphPairing"] == "plus";
        if plus && self.is_morph(incoming) {
            return !target.items.iter().flatten().any(|i| self.is_morph(i));
        }
        let cap = self.gd.equip_slots(&target.id).max(1) as usize;
        target
            .items
            .iter()
            .flatten()
            .filter(|p| !plus || !self.is_morph(p))
            .count()
            < cap
    }

    /// Whether `equip` would accept this pair, including built-in refusals and the full-slot guard
    /// for consumable equipment (only target-bound upgrade items or all-full triple completions may replace).
    pub fn can_equip(&self, seat: usize, item_uid: u64, target_uid: u64) -> bool {
        if self.equip_check(seat, item_uid, target_uid, None).is_err() {
            return false;
        }
        let ps = &self.players[seat];
        let (Some(item), Some(target)) = (map_piece(ps, item_uid), map_piece(ps, target_uid))
        else {
            return false;
        };
        let keys = crate::builtin_meta::item_handler_keys(&self.gd, &item.id);
        let has = |list: &[&str]| keys.iter().any(|k| list.contains(k));
        if has(&["use_equip_upgrade_char", "equip_round_start_upgrade_char"])
            && self.gd.is_golden(&target.id)
        {
            return false;
        }
        if has(&[
            "use_equip_recruit_new_char_and_give_char_to_player_most_bond",
            "equip_tier_recr_gift",
            "use_equip_give_char_to_player_most_bond",
        ]) && ps.chess(&self.gd, &target.id).is_some_and(chess_is_diy)
        {
            return false;
        }
        true
    }

    fn apply_equip(
        &mut self,
        seat: usize,
        item_uid: u64,
        target_uid: u64,
        replace: Option<u64>,
    ) -> MoveResult {
        self.equip_check(seat, item_uid, target_uid, replace)?;
        let ps = &self.players[seat];
        let il = ps.find(item_uid).unwrap();
        let item = ps.piece_at(il).unwrap().clone();
        let rec = self.gd.item(&item.id).unwrap();
        let target = map_piece(ps, target_uid).unwrap().clone();
        let golden = truthy(&rec["isGolden"]);
        if rec["kind"]
            .as_str()
            .is_some_and(|k| k.starts_with("consume_on_equip"))
        {
            let off = self.take_replaced(seat, target_uid, replace, &item);
            let holder = map_piece(&self.players[seat], target_uid)
                .cloned()
                .unwrap_or(target.clone());
            let ev = self.dispatch_item_effect(seat,&item,Some(&holder),"onEquip",json!({"item":item,"target":holder,"golden":golden,"keep":false,"error":null,"consumed":true}));
            if truthy(&ev["error"]) {
                if let Some((idx, piece)) = off {
                    let ps = &mut self.players[seat];
                    if let Some(loc) = ps.find(target_uid) {
                        let items = ps
                            .piece_at_mut(loc)
                            .unwrap()
                            .items
                            .get_or_insert_with(Vec::new);
                        items.insert(idx.min(items.len()), piece);
                    }
                }
                return Err(effect_error(&ev));
            }
            if let Some((_, old)) = off {
                self.item_destroy_event(seat, &old, Some(&holder), "replace");
                self.release_item_stock(&old);
            }
            let ps = &mut self.players[seat];
            if let Some(loc) = ps.find(item_uid).filter(|l| l.item_index.is_none()) {
                ps.detach(loc);
            }
            if truthy(&ev["keep"]) {
                self.attach(seat, target_uid, item.clone(), None);
            }
            if self.players[seat].find(item_uid).is_none() {
                self.release_item_stock(&item);
            }
        } else {
            self.players[seat].detach(il);
            if self.completes_item_merge(seat, &item.id)
                && self
                    .merge_item(seat, &item.id, Some(item.clone()))
                    .is_some()
            {
                self.recompute_player(seat);
                return Ok(());
            }
            self.attach(seat, target_uid, item.clone(), replace);
            let holder = map_piece(&self.players[seat], target_uid)
                .cloned()
                .unwrap_or(target);
            bump(&mut self.players[seat].stats, "itemsEquipped", 1.);
            self.dispatch_item_effect(
                seat,
                &item,
                Some(&holder),
                "onEquip",
                json!({"item":item,"target":holder,"golden":golden,"consumed":false}),
            );
            self.check_item_merges(seat, false);
            self.recompute_player(seat);
            return Ok(());
        }
        bump(&mut self.players[seat].stats, "itemsEquipped", 1.);
        self.check_item_merges(seat, false);
        self.recompute_player(seat);
        Ok(())
    }

    pub fn use_art(&mut self, seat: usize, uid: u64, tile: Tile, dir: &Value) -> MoveResult {
        self.apply_use_art(seat, uid, tile, dir)
    }

    fn apply_use_art(&mut self, seat: usize, uid: u64, tile: Tile, dir: &Value) -> MoveResult {
        self.gate(seat)?;
        let dir = board::parse_dir(dir).ok_or(MoveError("BAD_TARGET", Some("bad dir")))?;
        let ps = &self.players[seat];
        let loc = ps
            .find(uid)
            .filter(|l| l.item_index.is_none() && !matches!(l.area, Area::Board(_)))
            .ok_or(BAD_TARGET)?;
        let item = ps
            .piece_at(loc)
            .filter(|p| p.kind == PieceKind::Item)
            .cloned()
            .ok_or(BAD_TARGET)?;
        let rec = self
            .gd
            .item(&item.id)
            .filter(|r| r["itemType"] == "MAGIC")
            .ok_or(MoveError("BAD_TARGET", Some("not an art")))?;
        if !board::in_field(tile) {
            return Err(MoveError("BAD_TILE", None));
        }
        if ps.round.get("arts").and_then(int).unwrap_or(0) >= self.gd.max_arts_per_round() {
            return Err(MoveError("BAD_TARGET", Some("art limit")));
        }
        if self
            .meta_registry
            .get(&self.item_handler_key(&item.id))
            .is_none()
            && !crate::builtin_meta::has_item_handler(&self.gd, &item.id)
        {
            return Err(MoveError("BAD_TARGET", Some("effect not available")));
        }
        let targets = art_targets(ps, rec, tile, dir);
        let ev = self.dispatch_item_effect(seat,&item,None,"onArt",json!({"item":item,"row":tile.0,"col":tile.1,"dir":dir,"targets":targets,"error":null,"used":true}));
        if truthy(&ev["error"]) {
            return Err(effect_error(&ev));
        }
        if ev["used"] != false {
            let ps = &mut self.players[seat];
            if let Some(loc) = ps.find(uid) {
                ps.detach(loc);
            }
            bump(&mut ps.round, "arts", 1.);
            self.release_item_stock(&item);
        }
        self.recompute_player(seat);
        Ok(())
    }

    pub fn destroy_item(&mut self, seat: usize, uid: u64) -> MoveResult {
        self.apply_destroy_item(seat, uid)
    }

    fn apply_destroy_item(&mut self, seat: usize, uid: u64) -> MoveResult {
        self.gate(seat)?;
        let ps = &mut self.players[seat];
        let loc = ps
            .find(uid)
            .filter(|&l| ps.piece_at(l).is_some_and(|p| p.kind == PieceKind::Item))
            .ok_or(MoveError("BAD_TARGET", Some("only items can be destroyed")))?;
        if loc.item_index.is_some() {
            return Err(MoveError("BAD_TARGET", Some("equipped items are locked")));
        }
        let item = ps.detach(loc).unwrap();
        self.release_item_stock(&item);
        self.item_destroy_event(seat, &item, None, "player");
        self.recompute_player(seat);
        Ok(())
    }

    pub fn unequip(&mut self, seat: usize, uid: u64) -> MoveResult {
        self.apply_unequip(seat, uid)
    }

    fn apply_unequip(&mut self, seat: usize, uid: u64) -> MoveResult {
        self.gate(seat)?;
        if self.state.rules["unequip"] != "allow" {
            return Err(MoveError("BAD_TARGET", Some("equipped items are locked")));
        }
        let ps = &mut self.players[seat];
        let loc = ps
            .find(uid)
            .filter(|l| l.item_index.is_some())
            .ok_or(BAD_TARGET)?;
        if ps.equip_hand(&self.gd) {
            if ps.hand_slot(&self.gd, PieceKind::Item).is_none() {
                return Err(HAND_FULL);
            }
            let item = ps.detach(loc).unwrap();
            let _ = ps.stow(
                &self.gd,
                item,
                true,
                Stow {
                    allow_temp: false,
                    ..Default::default()
                },
            );
        } else {
            let hand = board::free_slot(&ps.hand);
            let temp = board::free_slot(&ps.temp[..ps.temp.len().min(TEMP_SIZE)]);
            if hand.is_none() && temp.is_none() {
                return Err(HAND_FULL);
            }
            let item = ps.detach(loc).unwrap();
            if let Some(i) = hand {
                ps.hand[i] = Some(item);
            } else {
                ps.put_temp(&self.gd, temp.unwrap(), item, true);
            }
        }
        self.recompute_player(seat);
        Ok(())
    }

    pub(crate) fn destroy_piece(&mut self, seat: usize, uid: u64) -> bool {
        let ps = &mut self.players[seat];
        let Some(mut piece) = ps.find(uid).and_then(|l| ps.detach(l)) else {
            return false;
        };
        if piece.kind == PieceKind::Chess {
            ps.remove_tokens_of(uid);
            for item in piece.items.take().into_iter().flatten() {
                let _ = ps.stow(&self.gd, item, self.state.is_prep(), Stow::default());
            }
            ps.return_copies(&self.gd, &mut self.pool, &mut piece);
            self.check_item_merges(seat, false);
        } else {
            self.release_item_stock(&piece);
        }
        self.recompute_player(seat);
        true
    }
}

pub(crate) fn art_targets<'a>(
    ps: &'a crate::player_state::PlayerState,
    rec: &Value,
    tile: Tile,
    dir: &str,
) -> Vec<&'a Piece> {
    let mut offsets: Vec<_> = array(&rec["rangeGrid"])
        .iter()
        .filter_map(|r| int(&r[0]).zip(int(&r[1])))
        .collect();
    if offsets.is_empty() {
        offsets.push((0, 0));
    }
    offsets
        .into_iter()
        .filter_map(|offset| {
            let (dr, dc) = rotate_offset(offset, dir);
            let key = board::tile_key((tile.0 + dr, tile.1 + dc));
            ps.board.iter().find(|(k, _)| *k == key).map(|(_, p)| p)
        })
        .collect()
}

fn effect_error(ev: &Value) -> MoveError {
    match ev["error"].as_str() {
        Some("NO_FUNDS") => MoveError("NO_FUNDS", None),
        Some("BAD_TILE") => MoveError("BAD_TILE", None),
        Some("HAND_FULL") => HAND_FULL,
        _ => BAD_TARGET,
    }
}
