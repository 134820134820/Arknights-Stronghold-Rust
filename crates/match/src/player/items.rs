use super::{
    economy::{BAD_TARGET, HAND_FULL, bump},
    pieces::{Area, Stow},
    placement::{MoveError, MoveResult},
};
use crate::{
    map_piece,
    match_state::Match,
    player_state::{Piece, PieceKind},
    truthy,
};
use serde_json::{Value, json};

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
    fn take_replaced(
        &mut self,
        seat: usize,
        target: u64,
        replace: Option<u64>,
    ) -> Option<(usize, Piece)> {
        let ps = &self.players[seat];
        let loc = ps.find(target)?;
        let holder = ps.piece_at(loc)?;
        let items = holder.items.as_ref()?;
        if self.has_free_equip_slot(holder) {
            return None;
        }
        // A forced effect can attach to a full target without a named
        // replacement; it displaces the earliest item.
        let idx = match replace {
            Some(uid) => items.iter().position(|p| p.uid == uid)?,
            None => 0,
        };
        let piece = self.players[seat]
            .piece_at_mut(loc)?
            .items
            .as_mut()?
            .remove(idx);
        Some((idx, piece))
    }

    fn attach(&mut self, seat: usize, uid: u64, item: Piece, mut replace: Option<u64>) -> bool {
        while self.take_replaced(seat, uid, replace).is_some() {
            replace = None;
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

    /// Core rule checks of `equip` that do not depend on slot capacity or running the item's effect.
    pub(crate) fn equip_check_base(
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
        if item_forbids_diy(rec) && ps.chess(&self.gd, &target.id).is_some_and(chess_is_diy) {
            return Err(MoveError("BAD_TARGET", Some("diy")));
        }
        if replace.is_some_and(|uid| !target.items.iter().flatten().any(|p| p.uid == uid)) {
            return Err(MoveError(
                "BAD_TARGET",
                Some("replace: not equipped on the target"),
            ));
        }
        if rec["kind"]
            .as_str()
            .is_some_and(|k| k.starts_with("consume_on_equip"))
            && !crate::builtin_meta::has_item_handler(&self.gd, &item.id)
        {
            return Err(MoveError("BAD_TARGET", Some("effect not available")));
        }
        Ok(())
    }

    /// The rule checks of `equip` that do not depend on running the item's effect.
    ///
    /// A target with no free slot for the item takes it only once the player names the worn equipment to
    /// destroy (`replace`, one that the item would displace), for equipment and consumables alike.
    /// Equipment that completes a merge on the way takes no slot and destroys nothing, so it needs no choice.
    fn equip_check(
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
        let full = !self.has_free_equip_slot(target) && !self.equip_merges(seat, item);
        match (full, replace) {
            (true, None) => Err(MoveError(
                "BAD_TARGET",
                Some("equip slots full: name the equipment to destroy"),
            )),
            (false, Some(_)) => Err(MoveError("BAD_TARGET", Some("no replacement required"))),
            _ => Ok(()),
        }
    }

    /// Whether equipping `item` completes an item merge instead of taking a slot (`equip`).
    fn equip_merges(&self, seat: usize, item: &Piece) -> bool {
        let consume = self
            .gd
            .item(&item.id)
            .and_then(|r| r["kind"].as_str())
            .is_some_and(|k| k.starts_with("consume_on_equip"));
        // The item itself is still among the locations here (`equip` detaches it before the merge).
        !consume
            && self
                .item_merge_need(&item.id)
                .is_some_and(|n| self.item_locations(seat, &item.id).len() >= n)
    }

    fn has_free_equip_slot(&self, target: &Piece) -> bool {
        target.items.iter().flatten().count() < self.gd.equip_slots(&target.id).max(1) as usize
    }

    /// Whether `equip` would accept this pair destroying nothing worn (a full target: not without the choice of
    /// what to destroy), including built-in refusals.
    pub(crate) fn can_equip(&self, seat: usize, item_uid: u64, target_uid: u64) -> bool {
        self.can_equip_replacing(seat, item_uid, target_uid, None)
    }

    /// Whether `equip` would accept this pair destroying `replace` if the target has no free slot, including
    /// built-in refusals.
    pub(crate) fn can_equip_replacing(
        &self,
        seat: usize,
        item_uid: u64,
        target_uid: u64,
        replace: Option<u64>,
    ) -> bool {
        if self
            .equip_check(seat, item_uid, target_uid, replace)
            .is_err()
        {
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
        if has(&["equip_tier_recr_gift"])
            && ps.chess(&self.gd, &target.id).is_some_and(chess_is_diy)
        {
            return false;
        }
        true
    }

    pub fn equip(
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
            // Immediate upgrade consumables (e.g. golden Doctor Projection 5_04_e_b) return all
            // existing items on promotion; do not prematurely destroy a worn item before `promote`.
            let promotes_immediately = crate::builtin_meta::item_handler_keys(&self.gd, &item.id)
                .iter()
                .any(|k| *k == "use_equip_upgrade_char");
            let off = if promotes_immediately {
                None
            } else {
                self.take_replaced(seat, target_uid, replace)
            };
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
            let ps = &mut self.players[seat];
            if let Some(loc) = ps.find(item_uid).filter(|l| l.item_index.is_none()) {
                ps.detach(loc);
            }
            if truthy(&ev["keep"]) {
                self.attach(seat, target_uid, item.clone(), None);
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

    pub fn destroy_item(&mut self, seat: usize, uid: u64) -> MoveResult {
        self.gate(seat)?;
        let ps = &mut self.players[seat];
        let loc = ps
            .find(uid)
            .filter(|&l| ps.piece_at(l).is_some_and(|p| p.kind == PieceKind::Item))
            .ok_or(MoveError("BAD_TARGET", Some("only items can be destroyed")))?;
        if loc.item_index.is_some() {
            return Err(MoveError("BAD_TARGET", Some("equipped items are locked")));
        }
        ps.detach(loc);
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
                let _ = ps.stow(item, self.state.is_prep(), Stow::default());
            }
            ps.return_copies(&self.gd, &mut self.pool, &mut piece);
            self.check_item_merges(seat, false);
        }
        self.recompute_player(seat);
        true
    }
}

fn effect_error(ev: &Value) -> MoveError {
    match ev["error"].as_str() {
        Some("NO_FUNDS") => MoveError("NO_FUNDS", None),
        Some("BAD_TILE") => MoveError("BAD_TILE", None),
        Some("HAND_FULL") => HAND_FULL,
        _ => BAD_TARGET,
    }
}
