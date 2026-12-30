use super::common::TEMP_SIZE;
use crate::{
    array,
    board::{free_slot, parse_key},
    gamedata::GameData,
    match_state::MatchState,
    player_state::{Piece, PieceKind, PlayerState},
    pool::SharedPool,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Area {
    Board(usize),
    Hand(usize),
    Temp(usize),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Location {
    /// For equipped items this is the carrier's location.
    pub area: Area,
    pub item_index: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
pub struct Stow {
    pub allow_temp: bool,
    pub prefer_idx: Option<usize>,
}
impl Default for Stow {
    fn default() -> Self {
        Self {
            allow_temp: true,
            prefer_idx: None,
        }
    }
}

impl MatchState {
    pub fn new_piece(&mut self, kind: PieceKind, id: impl Into<String>) -> Piece {
        Piece {
            uid: self.next_uid(),
            kind,
            id: id.into(),
            pool_copies: 0,
            bought_round: self.round,
            meta: Map::new(),
            items: (kind == PieceKind::Chess).then(Vec::new),
            count: (kind == PieceKind::Token).then_some(1),
            owner_uid: None,
            dir: None,
            extra: Map::new(),
        }
    }
}

impl PlayerState {
    /// The equipment bar does not expose overflow pieces behind it.
    pub fn visible_temp(&self) -> &[Option<Piece>] {
        &self.temp[..self.temp.len().min(TEMP_SIZE)]
    }

    pub fn hand_slot(&self, kind: PieceKind) -> Option<usize> {
        if kind == PieceKind::Item {
            free_slot(self.visible_temp())
        } else {
            free_slot(&self.hand)
        }
    }

    pub fn item_cards(&self) -> impl Iterator<Item = &Piece> {
        self.hand
            .iter()
            .chain(&self.temp)
            .flatten()
            .filter(|p| p.kind == PieceKind::Item)
    }

    pub fn stow(&mut self, piece: Piece, prep: bool, opts: Stow) -> Result<Area, Piece> {
        let item = piece.kind == PieceKind::Item;
        let row = if item {
            self.visible_temp()
        } else {
            &self.hand
        };
        let idx = opts
            .prefer_idx
            .filter(|&i| row.get(i).is_some_and(Option::is_none))
            .or_else(|| self.hand_slot(piece.kind));
        if let Some(i) = idx {
            if item {
                self.put_temp(i, piece, prep);
                return Ok(Area::Temp(i));
            }
            self.temp_due.retain(|(uid, _)| *uid != piece.uid);
            self.hand[i] = Some(piece);
            return Ok(Area::Hand(i));
        }
        if !opts.allow_temp {
            return Err(piece);
        }
        let i = self.temp.len().max(TEMP_SIZE);
        self.put_temp(i, piece, prep);
        Ok(Area::Temp(i))
    }

    pub fn sell_price_of(&self, gd: &GameData, p: &Piece) -> f64 {
        p.meta
            .get("sellPrice")
            .and_then(Value::as_f64)
            .map_or_else(|| gd.sell_price(&p.id), |n| n.trunc().max(0.))
    }

    pub fn restore_fixed_price(&self, gd: &GameData, p: &mut Piece) {
        let garrisons = self.chess(gd, &p.id).map_or(&[][..], |rec| array(&rec["garrisonIds"]));
        let fixed = garrisons.iter().filter_map(|id| gd.garrison(id.as_str()?)).find(|g| {
            g["eventType"] == "SERVER_GAIN" && g["effectKey"] == "SERVER_SELF_SELL_PRICE_FIXED"
        });
        if let Some(price) = fixed.map(|g| &g["bb"]["price"]).filter(|price| price.is_number()) {
            p.meta.insert("sellPrice".into(), price.clone());
            p.meta.insert("sellBonus".into(), json!(0.));
            p.meta.insert("sellFixed".into(), json!(true));
        }
    }

    fn locations(&self) -> impl Iterator<Item = (Area, &Piece)> {
        self.hand
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.as_ref().map(|p| (Area::Hand(i), p)))
            .chain(
                self.temp
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| p.as_ref().map(|p| (Area::Temp(i), p))),
            )
            .chain(
                self.board
                    .iter()
                    .enumerate()
                    .map(|(i, (_, p))| (Area::Board(i), p)),
            )
    }

    pub fn find(&self, uid: u64) -> Option<Location> {
        self.locations().find_map(|(area, p)| {
            if p.uid == uid {
                Some(Location {
                    area,
                    item_index: None,
                })
            } else {
                p.items
                    .as_ref()?
                    .iter()
                    .position(|p| p.uid == uid)
                    .map(|i| Location {
                        area,
                        item_index: Some(i),
                    })
            }
        })
    }

    pub fn piece_at(&self, loc: Location) -> Option<&Piece> {
        let p = match loc.area {
            Area::Hand(i) => self.hand.get(i)?.as_ref()?,
            Area::Temp(i) => self.temp.get(i)?.as_ref()?,
            Area::Board(i) => &self.board.get(i)?.1,
        };
        match loc.item_index {
            Some(i) => p.items.as_ref()?.get(i),
            None => Some(p),
        }
    }

    pub fn piece_at_mut(&mut self, loc: Location) -> Option<&mut Piece> {
        let p = match loc.area {
            Area::Hand(i) => self.hand.get_mut(i)?.as_mut()?,
            Area::Temp(i) => self.temp.get_mut(i)?.as_mut()?,
            Area::Board(i) => &mut self.board.get_mut(i)?.1,
        };
        match loc.item_index {
            Some(i) => p.items.as_mut()?.get_mut(i),
            None => Some(p),
        }
    }

    pub fn detach(&mut self, loc: Location) -> Option<Piece> {
        self.piece_at(loc)?;
        if let Some(i) = loc.item_index {
            return Some(
                self.piece_at_mut(Location {
                    item_index: None,
                    ..loc
                })?
                .items
                .as_mut()?
                .remove(i),
            );
        }
        match loc.area {
            Area::Hand(i) => self.hand[i].take(),
            Area::Temp(i) => {
                let piece = self.temp[i].take()?;
                self.temp_due.retain(|(uid, _)| *uid != piece.uid);
                Some(piece)
            }
            Area::Board(i) => Some(self.board.remove(i).1),
        }
    }

    pub fn board_order(&self) -> Vec<(&str, &Piece)> {
        let mut rows: Vec<_> = self.board.iter().map(|(k, p)| (k.as_str(), p)).collect();
        rows.sort_by_key(|(k, _)| parse_key(k).map(|(r, c)| (-r, c)));
        rows
    }

    pub fn all_chess(&self) -> Vec<&Piece> {
        self.board_order()
            .into_iter()
            .map(|(_, p)| p)
            .chain(self.hand.iter().chain(&self.temp).flatten())
            .filter(|p| p.kind == PieceKind::Chess)
            .collect()
    }

    pub fn chess_locations(&self) -> Vec<Location> {
        let mut out: Vec<_> = self
            .locations()
            .filter(|(_, p)| p.kind == PieceKind::Chess)
            .map(|(area, _)| Location {
                area,
                item_index: None,
            })
            .collect();
        out.sort_by_key(|l| match l.area {
            Area::Temp(i) => (0, 0, i),
            Area::Hand(i) => (1, 0, i),
            Area::Board(i) => {
                let (r, c) = parse_key(&self.board[i].0).unwrap_or_default();
                (2, -r, c as usize)
            }
        });
        out
    }

    /// The pieces waiting behind a full equipment bar or hand.
    pub fn temp_pieces(&self) -> impl Iterator<Item = &Piece> {
        self.temp.iter().skip(TEMP_SIZE).flatten()
    }

    pub fn fill_hand_from_temp(&mut self, prep: bool) -> usize {
        let mut moved = 0;
        for j in TEMP_SIZE..self.temp.len() {
            let Some(p) = self.temp[j].as_ref() else {
                continue;
            };
            let Some(i) = self.hand_slot(p.kind) else {
                continue;
            };
            let p = self
                .detach(Location {
                    area: Area::Temp(j),
                    item_index: None,
                })
                .unwrap();
            if p.kind == PieceKind::Item {
                self.put_temp(i, p, prep);
            } else {
                self.hand[i] = Some(p);
            }
            moved += 1;
        }
        let mut j = 0;
        self.temp.retain(|p| {
            let keep = j < TEMP_SIZE || p.is_some();
            j += 1;
            keep
        });
        moved
    }

    pub fn return_copies(&mut self, gd: &GameData, pool: &mut SharedPool, piece: &mut Piece) {
        if piece.kind == PieceKind::Chess && piece.pool_copies > 0 {
            let base = gd.base_id_of(&piece.id);
            self.pool_of(pool, &base).give(&base, piece.pool_copies);
            piece.pool_copies = 0;
        }
    }

    pub fn remove_tokens_of(&mut self, uid: u64) {
        let mine = |p: &Piece| p.kind == PieceKind::Token && p.owner_uid == Some(uid);
        self.board.retain(|(_, p)| !mine(p));
        for slot in self.hand.iter_mut().chain(&mut self.temp) {
            if slot.as_ref().is_some_and(mine) {
                *slot = None;
            }
        }
    }

    /// Map local piece IDs to the IDs in the observed inventory.
    pub fn renumber(&mut self, names: &BTreeMap<u64, u64>) {
        let name = |uid: u64| names.get(&uid).copied().unwrap_or(uid);
        let mut present = BTreeSet::new();
        for p in self
            .board
            .iter_mut()
            .map(|(_, p)| p)
            .chain(self.hand.iter_mut().chain(&mut self.temp).flatten())
        {
            p.uid = name(p.uid);
            p.owner_uid = p.owner_uid.map(name);
            present.insert(p.uid);
            for item in p.items.iter_mut().flatten() {
                item.uid = name(item.uid);
                present.insert(item.uid);
            }
        }
        for (uid, _) in &mut self.temp_due {
            *uid = name(*uid);
        }
        for mark in &mut self.command_marks {
            if let Some(uid) = mark["uid"].as_u64() {
                mark["uid"] = json!(name(uid));
            }
        }
        for (key, value) in std::mem::take(&mut self.counters) {
            let owned = key.split_once(':').and_then(|(kind, uid)| {
                let uid = uid.parse().ok().filter(|_| kind == "passbook")?;
                Some((kind, name(uid)))
            });
            match owned {
                Some((kind, uid)) if present.contains(&uid) => {
                    self.counters.insert(format!("{kind}:{uid}"), value);
                }
                Some(_) => {}
                None => {
                    self.counters.insert(key, value);
                }
            }
        }
    }

    pub fn token_count_of(&self, owner_uid: u64, id: &str) -> i32 {
        self.locations()
            .filter(|(_, p)| {
                p.kind == PieceKind::Token && p.owner_uid == Some(owner_uid) && p.id == id
            })
            .map(|(_, p)| p.count())
            .sum()
    }

    pub fn piece_round_count(p: &Piece, round: i32, key: &str) -> f64 {
        let counter = p.meta.get("round").unwrap_or(&Value::Null);
        if counter["r"] == round {
            counter["n"][key].as_f64().unwrap_or(0.)
        } else {
            0.
        }
    }

    pub fn bump_piece_round_count(p: &mut Piece, round: i32, key: &str, n: f64) -> f64 {
        if !n.is_finite() {
            return 0.;
        }
        let next = Self::piece_round_count(p, round, key) + n;
        let row = p.meta.entry("round").or_insert(Value::Null);
        if row["r"] != round {
            *row = json!({"r":round,"n":{}});
        }
        row["n"][key] = json!(next);
        next
    }
}

/// Every fielded operator's summons that are neither on the field nor in the hand, as far as the hand has room.
pub(crate) fn grant_fielded_tokens(gd: &GameData, state: &mut MatchState, ps: &mut PlayerState) {
    let owners: Vec<_> = ps
        .board
        .iter()
        .filter(|(_, p)| p.kind == PieceKind::Chess)
        .map(|(_, p)| p.clone())
        .collect();
    for owner in &owners {
        grant_tokens_for(gd, state, ps, owner);
    }
}

pub fn grant_tokens_for(
    gd: &GameData,
    state: &mut MatchState,
    ps: &mut PlayerState,
    owner: &Piece,
) {
    let Some(rec) = ps
        .chess(gd, &owner.id)
        .filter(|_| owner.kind == PieceKind::Chess)
    else {
        return;
    };
    if crate::array(&rec["tokens"]).is_empty() || ps.fields_stand_in(gd, rec) {
        return;
    }
    let stock = ps.placeable_tokens(gd, &owner.id, &ps.loadout_for(gd, rec));
    for row in stock {
        let id = row["tokenId"].as_str().unwrap();
        let missing = crate::int(&row["count"]).unwrap_or(0) - ps.token_count_of(owner.uid, id);
        if missing <= 0 {
            continue;
        }
        if let Some(p) =
            ps.hand.iter_mut().chain(&mut ps.temp).flatten().find(|p| {
                p.kind == PieceKind::Token && p.owner_uid == Some(owner.uid) && p.id == id
            })
        {
            p.count = Some(p.count() + missing);
        } else if ps.hand_slot(PieceKind::Token).is_some() {
            let mut p = state.new_piece(PieceKind::Token, id);
            p.count = Some(missing);
            p.owner_uid = Some(owner.uid);
            let _ = ps.stow(p, state.is_prep(), Stow::default());
        }
    }
}
