use super::common::TEMP_SIZE;
use crate::{
    board::{free_slot, parse_key},
    gamedata::GameData,
    match_state::MatchState,
    player_state::{Piece, PieceKind, PlayerState},
    pool::SharedPool,
};
use serde_json::{Map, Value, json};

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
    pub to_temp: bool,
    pub prefer_idx: Option<usize>,
}
impl Default for Stow {
    fn default() -> Self {
        Self {
            allow_temp: true,
            to_temp: false,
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
    pub fn hand_slot(&self, gd: &GameData, kind: PieceKind) -> Option<usize> {
        if self.equip_hand(gd) && kind == PieceKind::Item {
            free_slot(&self.temp[..self.temp.len().min(TEMP_SIZE)])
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

    fn stow_split(
        &mut self,
        gd: &GameData,
        piece: Piece,
        prep: bool,
        opts: Stow,
    ) -> Result<Area, Piece> {
        let item = piece.kind == PieceKind::Item;
        let row = if item {
            &self.temp[..self.temp.len().min(TEMP_SIZE)]
        } else {
            &self.hand
        };
        let idx = opts
            .prefer_idx
            .filter(|&i| row.get(i).is_some_and(Option::is_none))
            .or_else(|| self.hand_slot(gd, piece.kind));
        if let Some(i) = idx {
            if item {
                self.put_temp(gd, i, piece, prep);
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
        self.put_temp(gd, i, piece, prep);
        Ok(Area::Temp(i))
    }

    pub fn stow(
        &mut self,
        gd: &GameData,
        piece: Piece,
        prep: bool,
        opts: Stow,
    ) -> Result<Area, Piece> {
        if self.equip_hand(gd) {
            return self.stow_split(gd, piece, prep, opts);
        }
        if !opts.to_temp {
            if let Some(i) = opts
                .prefer_idx
                .filter(|&i| self.hand.get(i).is_some_and(Option::is_none))
                .or_else(|| free_slot(&self.hand))
            {
                self.hand[i] = Some(piece);
                return Ok(Area::Hand(i));
            }
            if !opts.allow_temp {
                return Err(piece);
            }
        }
        let i = (self.temp.len() <= TEMP_SIZE)
            .then(|| free_slot(&self.temp))
            .flatten()
            .unwrap_or(self.temp.len());
        self.put_temp(gd, i, piece, prep);
        Ok(Area::Temp(i))
    }

    pub fn sell_price_of(&self, gd: &GameData, p: &Piece) -> f64 {
        p.meta
            .get("sellPrice")
            .and_then(Value::as_f64)
            .map_or_else(|| gd.sell_price(&p.id), |n| n.trunc().max(0.))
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

    pub fn temp_pieces(&self, gd: &GameData) -> Vec<&Piece> {
        self.temp_indices(gd)
            .into_iter()
            .filter_map(|i| self.temp[i].as_ref())
            .collect()
    }

    fn temp_indices(&self, gd: &GameData) -> Vec<usize> {
        let start = self.temp.len().min(TEMP_SIZE);
        let visible = if self.equip_hand(gd) { 0 } else { start };
        (0..visible).rev().chain(start..self.temp.len()).collect()
    }

    fn fill_split_hand(&mut self, gd: &GameData, prep: bool) -> usize {
        let mut moved = 0;
        for j in TEMP_SIZE..self.temp.len() {
            let Some(p) = self.temp[j].as_ref() else {
                continue;
            };
            let Some(i) = self.hand_slot(gd, p.kind) else {
                continue;
            };
            let p = self
                .detach(Location {
                    area: Area::Temp(j),
                    item_index: None,
                })
                .unwrap();
            if p.kind == PieceKind::Item {
                self.put_temp(gd, i, p, prep);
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

    pub fn fill_hand_from_temp(&mut self, gd: &GameData, prep: bool) -> usize {
        if self.equip_hand(gd) {
            return self.fill_split_hand(gd, prep);
        }
        let mut moved = 0;
        for j in self.temp_indices(gd) {
            if self.temp[j].is_none() {
                continue;
            }
            let Some(i) = free_slot(&self.hand) else {
                break;
            };
            self.hand[i] = self.detach(Location {
                area: Area::Temp(j),
                item_index: None,
            });
            moved += 1;
        }
        if self.temp.len() > TEMP_SIZE {
            let pending: Vec<_> = self
                .temp_indices(gd)
                .into_iter()
                .filter_map(|i| self.temp[i].take())
                .collect();
            self.temp.clear();
            self.temp.resize_with(TEMP_SIZE.max(pending.len()), || None);
            for (i, p) in pending.into_iter().enumerate() {
                self.temp[if i < TEMP_SIZE { TEMP_SIZE - 1 - i } else { i }] = Some(p);
            }
        }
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

    pub(crate) fn lift_tokens_of(
        &mut self,
        gd: &GameData,
        uid: u64,
        keep: Option<u64>,
        prep: bool,
    ) {
        let uids: Vec<_> = self
            .board
            .iter()
            .filter(|(_, p)| {
                p.kind == PieceKind::Token && p.owner_uid == Some(uid) && Some(p.uid) != keep
            })
            .map(|(_, p)| p.uid)
            .collect();
        for uid in uids {
            if let Some(p) = self.find(uid).and_then(|l| self.detach(l)) {
                let _ = self.return_token(gd, p, None, true, prep);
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
    if ps.fields_stand_in(gd, rec) {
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
        } else {
            let mut p = state.new_piece(PieceKind::Token, id);
            p.count = Some(missing);
            p.owner_uid = Some(owner.uid);
            let _ = ps.stow(gd, p, state.is_prep(), Stow::default());
        }
    }
}

impl PlayerState {
    pub fn resolve_stash(
        &mut self,
        gd: &GameData,
        state: &MatchState,
        pool: &mut SharedPool,
        item_pool: &mut crate::pool::SharedItemPool,
        events: &mut Vec<crate::flow::infra::EffectEvent>,
    ) -> usize {
        let due: Vec<_> = self
            .temp_pieces(gd)
            .into_iter()
            .filter(|p| self.temp_due(gd, p.uid) <= f64::from(self.preps_ended))
            .map(|p| p.uid)
            .collect();
        for &uid in &due {
            let Some(mut p) = self.find(uid).and_then(|loc| self.detach(loc)) else {
                continue;
            };
            if p.kind == PieceKind::Chess {
                self.remove_tokens_of(uid);
                self.return_copies(gd, pool, &mut p);
                for it in p.items.iter().flatten() {
                    item_pool.repay(&it.id, item_pool.need(&it.id));
                }
            } else if p.kind == PieceKind::Item {
                item_pool.repay(&p.id, item_pool.need(&p.id));
            }
        }
        if !due.is_empty() {
            self.recompute(gd, state, events);
        }
        due.len()
    }
}

impl crate::match_state::Match {
    pub fn reconcile_tokens_for(&mut self, player: usize, owner: &Piece) {
        let ps = &mut self.players[player];
        let gd = &self.gd;
        let deployed = ps.board.iter().any(|(_, p)| p.uid == owner.uid);
        let stock = if deployed {
            ps.chess(gd, &owner.id)
                .filter(|rec| !ps.fields_stand_in(gd, rec))
                .map(|rec| ps.placeable_tokens(gd, &owner.id, &ps.loadout_for(gd, rec)))
                .unwrap_or_default()
        } else {
            vec![]
        };
        let mut remaining: std::collections::BTreeMap<_, _> = stock
            .iter()
            .filter_map(|r| Some((r["tokenId"].as_str()?, crate::int(&r["count"])?)))
            .collect();
        let uids: Vec<_> = ps
            .board_order()
            .into_iter()
            .map(|(_, p)| p)
            .chain(ps.hand.iter().chain(&ps.temp).flatten())
            .filter(|p| p.kind == PieceKind::Token && p.owner_uid == Some(owner.uid))
            .map(|p| p.uid)
            .collect();
        for uid in uids {
            let Some(loc) = ps.find(uid) else {
                continue;
            };
            let Some(p) = ps.piece_at_mut(loc) else {
                continue;
            };
            let left = remaining.get_mut(p.id.as_str());
            let n = left.as_deref().copied().unwrap_or(0).min(p.count());
            if n > 0 {
                *left.unwrap() -= n;
                p.count = Some(n);
            } else {
                ps.detach(loc);
            }
        }
        if deployed {
            grant_tokens_for(gd, &mut self.state, ps, owner);
        }
    }
}
