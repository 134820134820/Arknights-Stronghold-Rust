//! Rebuild all visible slots without triggering rewards, merges or milestones.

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
    // Convert free deployment slots using the rules for each piece.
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
    // Keep identifiers for new pieces distinct from observed ones.
    game.state.uid_seq = old_uid.max(uids.last().copied().unwrap_or(0));
    if let Some(old) = prior {
        // Public board rows are sorted by tile. Preserve acquisition/move
        // order for command targeting, which iterates the stored board.
        ps.board.sort_by_key(|(tile, _)| {
            old.board
                .iter()
                .position(|(k, _)| k == tile)
                .unwrap_or(usize::MAX)
        });
        let recall = |piece: &mut Piece| {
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
        };
        for piece in ps
            .board
            .iter_mut()
            .map(|(_, p)| p)
            .chain(ps.hand.iter_mut().chain(&mut ps.temp).flatten())
        {
            recall(piece);
            piece.items.iter_mut().flatten().for_each(recall);
        }
    }
    game.recount_pools();
    let ps = &mut game.players[seat];
    // Ask the same game rule that grants tokens when deploying an operator.
    // This includes DIY operators, the selected skill, and stand-ins.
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
    // Masters whose range covers a deployed summon. An unlimited one is in reach of all.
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
    // Assign explicit and known owners first.
    for tok in &mut summons {
        if tok.owner_uid.is_none() {
            tok.owner_uid = prior
                .and_then(|old| old.find(tok.uid).and_then(|loc| old.piece_at(loc)))
                .filter(|p| p.kind == PieceKind::Token && p.id == tok.id)
                .and_then(|p| p.owner_uid);
        }
    }
    // Then the stacks and the summons with the fewest masters in reach.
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

struct Card<'a> {
    uid: u64,
    kind: PieceKind,
    id: &'a str,
    /// Area and position. An item worn is at its wearer.
    place: (u8, u64, u64),
    worn: Vec<&'a str>,
}

/// Match pieces by kind and position or equipment. Break ties in order.
pub fn recognize(old: &PlayerState, me: &Value) -> BTreeMap<u64, u64> {
    let mut names = BTreeMap::new();
    let (mut units, mut items) = (Vec::new(), Vec::new());
    let places = old
        .board
        .iter()
        .filter_map(|(key, p)| {
            let (row, col) = board::parse_key(key)?;
            Some(((0, row as u64, col as u64), p))
        })
        .chain([&old.hand, &old.temp].into_iter().zip(1..).flat_map(|(slots, area)| {
            let slots = slots.iter().enumerate();
            slots.filter_map(move |(i, p)| Some(((area, i as u64, 0), p.as_ref()?)))
        }));
    for (place, p) in places {
        let worn = p.items.iter().flatten().map(|i| i.id.as_str()).collect();
        let list = if p.kind == PieceKind::Item { &mut items } else { &mut units };
        list.push(Card { uid: p.uid, kind: p.kind, id: &p.id, place, worn });
    }
    let (mut seen_units, mut seen_items) = (Vec::new(), Vec::new());
    for (area, key) in (0..).zip(["board", "hand", "temp"]) {
        for (i, row) in me[key].as_array().into_iter().flatten().enumerate() {
            let place = if area == 0 {
                (0, row["row"].as_u64().unwrap_or(0), row["col"].as_u64().unwrap_or(0))
            } else {
                (area, i as u64, 0)
            };
            let gear = row["items"].as_array().map(Vec::as_slice).unwrap_or_default();
            let worn = gear.iter().filter_map(|i| i["id"].as_str()).collect();
            if let (Ok(kind), Some(id), Some(uid)) =
                (field(row, "kind"), row["id"].as_str(), row["uid"].as_u64())
            {
                let list = if kind == PieceKind::Item { &mut seen_items } else { &mut seen_units };
                list.push(Card { uid, kind, id, place, worn });
                for (slot, item) in gear.iter().enumerate() {
                    if let (Some(id), Some(at)) = (item["id"].as_str(), item["uid"].as_u64()) {
                        let (kind, place) = (PieceKind::Item, (3, uid, slot as u64));
                        seen_items.push(Card { uid: at, kind, id, place, worn: vec![] });
                    }
                }
            }
        }
    }
    let seen: BTreeSet<u64> = seen_units.iter().chain(&seen_items).map(|c| c.uid).collect();
    let mut hidden = pair(units, seen_units, &mut names);
    for p in old.all_chess() {
        let wearer = names.get(&p.uid).copied().unwrap_or(p.uid);
        for (slot, item) in p.items.iter().flatten().enumerate() {
            let (kind, place) = (PieceKind::Item, (3, wearer, slot as u64));
            items.push(Card { uid: item.uid, kind, id: &item.id, place, worn: vec![] });
        }
    }
    hidden.extend(pair(items, seen_items, &mut names));
    let mut last = seen.iter().chain(names.keys()).chain(&hidden).copied().max().unwrap_or(0);
    for uid in hidden.into_iter().filter(|uid| seen.contains(uid)) {
        last += 1;
        names.insert(uid, last);
    }
    names
}

fn pair(mut old: Vec<Card>, mut seen: Vec<Card>, names: &mut BTreeMap<u64, u64>) -> Vec<u64> {
    let same = |a: &Card, b: &Card| a.kind == b.kind && a.id == b.id;
    let rules: [&dyn Fn(&Card, &Card) -> bool; 4] = [
        &|a, b| a.uid == b.uid,
        &|a, b| a.place == b.place && a.worn == b.worn,
        &|a, b| a.worn == b.worn,
        &|_, _| true,
    ];
    for rule in rules {
        seen.retain(|b| {
            let Some(i) = old.iter().position(|a| same(a, b) && rule(a, b)) else {
                return true;
            };
            let a = old.remove(i);
            if a.uid != b.uid {
                names.insert(a.uid, b.uid);
            }
            false
        });
    }
    old.into_iter().map(|a| a.uid).collect()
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
        p.pool_copies = game.gd.copies_in(id);
        let ps = &game.players[seat];
        match field::<Option<f64>>(row, "sellPrice")? {
            None => ps.restore_fixed_price(&game.gd, &mut p),
            Some(price) if price != ps.sell_price_of(&game.gd, &p) => {
                p.meta.insert("sellPrice".into(), price.into());
            }
            Some(_) => {}
        }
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
