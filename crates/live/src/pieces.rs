//! Rebuild the inventory as it is seen, empty positions included. Reading it grants no summon, merges nothing and
//! triggers no bond.

use crate::field;
use serde_json::Value;
use simcore_match::{
    board,
    match_state::Match,
    player_state::{Piece, PieceKind, PlayerState},
};
use std::collections::{BTreeMap, BTreeSet};

pub fn read(
    game: &mut Match,
    seat: usize,
    me: &Value,
    prior: Option<&PlayerState>,
) -> Result<(), String> {
    let old_uid = game.state.uid_seq;
    let mut uids = BTreeSet::new();
    let mut tiles = BTreeSet::new();
    for row in crate::rows(me, "board")? {
        let tile = (field(row, "row")?, field(row, "col")?);
        if !board::in_field(tile) || !tiles.insert(tile) {
            return Err("duplicate or out-of-bounds board tile".into());
        }
        let mut p = piece(game, seat, row, &mut uids)?;
        if p.kind == PieceKind::Item || p.count() != 1 {
            return Err("invalid piece or stack on board".into());
        }
        p.dir = Some(
            board::parse_dir(
                row.get("dir")
                    .filter(|d| d.is_string())
                    .ok_or("missing dir")?,
            )
            .ok_or("invalid board direction")?
            .to_owned(),
        );
        game.players[seat].board.push((board::tile_key(tile), p));
    }
    for area in ["hand", "temp"] {
        let slots = crate::rows(me, area)?;
        let limit = if area == "hand" {
            game.players[seat].hand.len()
        } else {
            game.players[seat].visible_temp().len()
        };
        if slots.len() > limit {
            return Err(format!("too many {area} positions"));
        }
        for (idx, row) in slots.iter().enumerate().filter(|(_, row)| !row.is_null()) {
            let p = piece(game, seat, row, &mut uids)?;
            let ps = &mut game.players[seat];
            if area == "hand" {
                ps.hand[idx] = Some(p);
            } else {
                ps.put_temp(idx, p, true);
            }
        }
    }
    let ps = &mut game.players[seat];
    // The view may give the free deployment slots. The match rules know which pieces take one; summons do not.
    let mut cap = field::<Option<i32>>(me, "deployCap")?;
    if let Some(left) = field::<Option<i32>>(me, "slotsLeft")? {
        let total = ps
            .deploy_count()
            .checked_add(left)
            .ok_or("invalid slotsLeft")?;
        if left < 0 || cap.is_some_and(|n| n != total) {
            return Err("slotsLeft and deployCap disagree".into());
        }
        cap = Some(total);
    }
    if let Some(n) = cap {
        if n < 1 {
            return Err("invalid deployCap".into());
        }
        ps.deploy_cap_bonus = n - game.gd.deploy_cap();
    }
    if ps.deploy_count() > ps.deploy_cap(&game.gd) {
        return Err("observed board exceeds deployCap".into());
    }
    // A move may create new pieces, whose IDs must not collide with those read.
    game.state.uid_seq = old_uid.max(uids.last().copied().unwrap_or(0));
    if let Some(old) = prior {
        // Commands go through the board in the order pieces were placed, not in the order they were read.
        ps.board.sort_by_key(|(tile, _)| {
            old.board
                .iter()
                .position(|(k, _)| k == tile)
                .unwrap_or(usize::MAX)
        });
        for piece in ps
            .board
            .iter_mut()
            .map(|(_, p)| p)
            .chain(ps.hand.iter_mut().chain(&mut ps.temp).flatten())
        {
            if let Some(prev) = old
                .find(piece.uid)
                .and_then(|loc| old.piece_at(loc))
                .filter(|q| q.kind == piece.kind && q.id == piece.id)
            {
                piece.bought_round = prev.bought_round;
                piece.pool_copies = prev.pool_copies;
                piece.meta = prev.meta.clone();
                piece.extra = prev.extra.clone();
            }
        }
    }
    // How many summons each operator can have, by the rule that grants them on deployment.
    let gd = &game.gd;
    let mut limits = BTreeMap::<String, BTreeMap<u64, i32>>::new();
    for (_, p) in ps.board.iter().filter(|(_, p)| p.kind == PieceKind::Chess) {
        let rec = ps.chess(gd, &p.id).ok_or("unknown summon master")?;
        if ps.fields_stand_in(gd, rec) {
            continue;
        }
        for stock in ps.placeable_tokens(gd, &p.id, &ps.loadout_for(gd, rec)) {
            limits
                .entry(field(&stock, "tokenId")?)
                .or_default()
                .insert(p.uid, field(&stock, "count")?);
        }
    }
    // Owners whose range covers a deployed summon. One without a range limit is in reach of all.
    let mut near = BTreeMap::<u64, BTreeSet<u64>>::new();
    for (key, tok) in ps.board.iter().filter(|(_, p)| p.kind == PieceKind::Token) {
        let tile = board::parse_key(key);
        for &uid in limits.get(&tok.id).into_iter().flat_map(BTreeMap::keys) {
            let mut tok = tok.clone();
            tok.owner_uid = Some(uid);
            let covers = |cells: Vec<_>| tile.is_some_and(|t| cells.contains(&t));
            if ps.summon_range(gd, &tok, None).is_none_or(covers)
                && !ps.summon_excluded(gd, &tok, None).is_some_and(covers)
            {
                near.entry(tok.uid).or_default().insert(uid);
            }
        }
    }
    let mut summons: Vec<_> = ps
        .board
        .iter_mut()
        .map(|(_, p)| p)
        .chain(ps.hand.iter_mut().chain(&mut ps.temp).flatten())
        .filter(|p| p.kind == PieceKind::Token)
        .collect();
    // Summons with a known owner count first, whatever order they were read in.
    for tok in &mut summons {
        if tok.owner_uid.is_none() {
            tok.owner_uid = prior
                .and_then(|old| old.find(tok.uid).and_then(|loc| old.piece_at(loc)))
                .filter(|p| p.kind == PieceKind::Token && p.id == tok.id)
                .and_then(|p| p.owner_uid);
        }
    }
    // Then the stacks and the summons with the fewest owners in reach.
    summons.sort_by_key(|p| {
        (
            p.owner_uid.is_none(),
            std::cmp::Reverse(p.count()),
            near.get(&p.uid).map_or(usize::MAX, BTreeSet::len),
        )
    });
    for tok in summons {
        let stock = limits
            .get_mut(&tok.id)
            .ok_or("no matching deployed summon owner")?;
        let master = if let Some(uid) = tok.owner_uid {
            uid
        } else {
            // Two operators of the same kind look alike, so either will do. Take one in reach.
            let near = near.get(&tok.uid);
            stock
                .iter()
                .filter(|(_, left)| **left >= tok.count())
                .map(|(&uid, _)| uid)
                .min_by_key(|uid| near.is_some_and(|near| !near.contains(uid)))
                .ok_or("more summons than the owner can grant")?
        };
        let left = stock.get_mut(&master).ok_or("invalid summon owner")?;
        if *left < tok.count() {
            return Err("more summons than the owner can grant".into());
        }
        *left -= tok.count();
        tok.owner_uid = Some(master);
    }
    Ok(())
}

fn reserve(row: &Value, taken: &mut BTreeSet<u64>) -> Result<u64, String> {
    let uid = field::<u64>(row, "uid")?;
    if uid == 0 || uid > i64::MAX as u64 || !taken.insert(uid) {
        return Err(format!("invalid or duplicate piece uid {uid}"));
    }
    Ok(uid)
}

fn piece(
    game: &mut Match,
    seat: usize,
    row: &Value,
    taken: &mut BTreeSet<u64>,
) -> Result<Piece, String> {
    let uid = reserve(row, taken)?;
    let kind: PieceKind = field(row, "kind")?;
    let id: &str = field(row, "id")?;
    let ps = &game.players[seat];
    let known = match kind {
        PieceKind::Chess => ps.chess(&game.gd, id),
        PieceKind::Item => game.gd.item(id),
        PieceKind::Token => ps.token(&game.gd, id),
    };
    if known.is_none() {
        return Err(format!("unknown {kind:?} id at uid {uid}"));
    }
    let mut p = game.state.new_piece(kind, id);
    p.uid = uid;
    if kind == PieceKind::Chess {
        let mut equipped = Vec::new();
        for item in crate::rows(row, "items")? {
            let id: &str = field(item, "id")?;
            if game.gd.item(id).is_none() {
                return Err(format!("unknown equipment at uid {uid}"));
            }
            let mut worn = game.state.new_piece(PieceKind::Item, id);
            worn.uid = reserve(item, taken)?;
            equipped.push(worn);
        }
        if equipped.len() > game.gd.equip_slots(id).max(1) as usize {
            return Err(format!("too many equipped items at uid {uid}"));
        }
        p.items = Some(equipped);
    } else if !row["items"].is_null()
        && row["items"]
            .as_array()
            .is_none_or(|items| !items.is_empty())
    {
        return Err("only operators wear equipment".into());
    }
    if kind == PieceKind::Token {
        p.owner_uid = field(row, "owner")?;
        if row.get("count").is_some() {
            p.count = Some(field::<i32>(row, "count")?);
            if p.count.is_some_and(|n| n < 1) {
                return Err("invalid summon count".into());
            }
        }
    }
    Ok(p)
}
