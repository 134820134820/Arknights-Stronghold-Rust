//! Single drags share their checks with placement and full-layout execution.
//! One mask per piece, indexed like deployMap. No match clone per candidate.
use super::{
    layout_moves::MoveStep,
    placement::{MoveError, MoveResult, OwnerAt, Reach},
};
use crate::{
    board::{DeployMap, Position, parse_key},
    gamedata::GameData,
    match_state::Match,
    player_state::{Piece, PieceKind, PlayerState},
};
use serde_json::Value;
use simcore_model::grid::Tile;

pub(crate) const DIRECTIONS: [&str; 4] = ["UP", "RIGHT", "DOWN", "LEFT"];

pub(crate) struct Drag<'a> {
    ps: &'a PlayerState,
    gd: &'a GameData,
    map: &'a DeployMap,
    round: i32,
    piece: &'a Piece,
    from: Option<Tile>,
    reach: Reach,
    board_full: bool,
}

impl<'a> Drag<'a> {
    pub(crate) fn new(
        ps: &'a PlayerState,
        gd: &'a GameData,
        map: &'a DeployMap,
        round: i32,
        piece: &'a Piece,
        from: Option<Tile>,
    ) -> Self {
        Self {
            ps,
            gd,
            map,
            round,
            piece,
            from,
            reach: ps.reach(gd, piece, None),
            board_full: from.is_none()
                && piece.kind == PieceKind::Chess
                && ps.deploy_count() >= ps.deploy_cap(gd),
        }
    }

    /// A single gesture needs a lookup. The mask scan already walks the
    /// unblocked map and can pass each (tile, terrain) pair directly.
    pub(super) fn target(&self, at: Tile) -> Option<(Tile, Position)> {
        self.map
            .iter()
            .copied()
            .find(|(tile, _)| *tile == at)
            .filter(|_| !self.ps.deployment_blocked(self.round, at))
    }

    /// Direction is independent of a landing except for turning a summoner in place.
    pub(super) fn landing(
        &self,
        (at, terrain): (Tile, Position),
        occupant: Option<&Piece>,
    ) -> MoveResult {
        self.check_landing((at, terrain), occupant, None)
    }

    fn check_landing(
        &self,
        (at, terrain): (Tile, Position),
        occupant: Option<&Piece>,
        reverse: Option<&Self>,
    ) -> MoveResult {
        let p = self.piece;
        let bad = MoveError("BAD_TILE", None);
        // A token dragged onto its own master must fit the master's *new* range.
        let owner_after = self
            .from
            .zip(occupant.filter(|q| Some(q.uid) == p.owner_uid))
            .map(|(tile, piece)| OwnerAt {
                tile,
                piece,
                dir: piece.dir(),
            });
        let legal = match owner_after {
            Some(ref owner) => self
                .ps
                .legal(self.gd, self.map, self.round, p, at, Some(owner)),
            None => self.reach.allows_visible(at, terrain),
        };
        if !legal {
            return Err(bad);
        }
        if let Some(source) = self.from {
            if let Some(q) = occupant
                && q.uid != p.uid
                && !(q.kind == PieceKind::Token && q.owner_uid == Some(p.uid))
                && !match reverse {
                    Some(drag) => drag.reach.allows(self.ps, self.map, self.round, source),
                    None => self
                        .ps
                        .legal(self.gd, self.map, self.round, q, source, None),
                }
            {
                return Err(bad);
            }
        } else if p.kind == PieceKind::Token {
            if occupant.is_some() {
                return Err(MoveError("BAD_TILE", Some("occupied")));
            }
            if !self
                .ps
                .board
                .iter()
                .any(|(_, h)| Some(h.uid) == p.owner_uid)
            {
                return Err(MoveError("BAD_TARGET", Some("owner not deployed")));
            }
        } else if self.board_full && !occupant.is_some_and(|q| q.kind == PieceKind::Chess) {
            return Err(MoveError("BOARD_FULL", None));
        }
        Ok(())
    }

    pub fn mask(&self, cell: (Tile, Position), occupant: Option<&Piece>) -> u8 {
        self.mask_inner(cell, occupant, None)
    }

    /// The observation already prepared the other piece's footprint on this
    /// board. Validate a swap with that footprint instead of reloading its kit.
    pub fn mask_against(&self, cell: (Tile, Position), other: Option<&Self>) -> u8 {
        self.mask_inner(cell, other.map(|d| d.piece), other)
    }

    fn mask_inner(
        &self,
        cell: (Tile, Position),
        occupant: Option<&Piece>,
        reverse: Option<&Self>,
    ) -> u8 {
        if self.check_landing(cell, occupant, reverse).is_err() {
            return 0;
        }
        let (at, _) = cell;
        if self.from != Some(at) {
            return 0b1111;
        }
        let mut mask = 0;
        for (i, dir) in DIRECTIONS.iter().enumerate() {
            if *dir != self.piece.dir() {
                mask |= 1 << i;
            }
        }
        mask
    }
}

impl PlayerState {
    /// Reserve order can decide which operator takes over a defeated carrier.
    /// A hand drag never targets equipment, hidden overflow or its own slot.
    pub(crate) fn hand_mask(&self, p: &Piece) -> u16 {
        if !self.hand.iter().flatten().any(|q| q.uid == p.uid) {
            return 0;
        }
        self.hand.iter().enumerate().fold(0, |mask, (i, slot)| {
            if slot
                .as_ref()
                .is_some_and(|q| q.uid == p.uid || q.kind == PieceKind::Item)
            {
                mask
            } else {
                mask | (1 << i)
            }
        })
    }

    /// Prefer merging a token into its stack. With a full hand a departing
    /// operator can still take the slot freed by its own stack disappearing.
    pub(crate) fn withdraw_slot(&self, p: &Piece) -> Option<usize> {
        let stack = self.hand.iter().position(|s| {
            s.as_ref().is_some_and(|q| {
                q.kind == PieceKind::Token
                    && match p.kind {
                        PieceKind::Token => q.owner_uid == p.owner_uid && q.id == p.id,
                        PieceKind::Chess => q.owner_uid == Some(p.uid),
                        PieceKind::Item => false,
                    }
            })
        });
        let free = crate::board::free_slot(&self.hand);
        if p.kind == PieceKind::Token {
            stack.or(free)
        } else {
            free.or(stack)
        }
    }
}

impl MoveStep {
    pub(super) fn drag(p: &Piece, from: Option<Tile>, target: Tile, dir: &'static str) -> Self {
        let op = match from {
            None => "deploy",
            Some(t) if t == target => "turn",
            Some(_) => "move",
        };
        Self {
            op,
            uid: p.uid,
            row: Some(target.0),
            col: Some(target.1),
            dir: Some(dir),
            idx: None,
            token: (p.kind == PieceKind::Token).then(|| p.id.clone()),
            owner: p.owner_uid,
        }
    }

    pub(super) fn to_hand(p: &Piece, idx: usize, op: &'static str) -> Self {
        Self {
            op,
            uid: p.uid,
            row: None,
            col: None,
            dir: None,
            idx: Some(idx),
            token: (p.kind == PieceKind::Token).then(|| p.id.clone()),
            owner: p.owner_uid,
        }
    }
}

impl Match {
    /// Decode a single public gesture. Neither the raw internal move parser nor
    /// a request-supplied owner can bypass the current seat's visible inventory.
    pub fn plan_move(&self, seat: usize, action: &Value) -> Result<MoveStep, String> {
        if !self.can_arrange(seat) {
            return Err("move requires unobstructed prep".into());
        }
        let bad = "action is not in legal moves";
        let args = action.as_array().ok_or(bad)?;
        let uid = action[1].as_u64().ok_or(bad)?;
        let ps = &self.players[seat];
        let board = ps.board.iter().find(|(_, p)| p.uid == uid);
        let from = board.and_then(|(key, _)| parse_key(key));
        let p = board
            .map(|(_, p)| p)
            .or_else(|| {
                ps.hand
                    .iter()
                    .chain(ps.visible_temp())
                    .flatten()
                    .find(|p| p.uid == uid)
            })
            .filter(|p| p.kind != PieceKind::Item)
            .ok_or(bad)?;
        if args.len() == 2 && action[0] == "withdraw" && from.is_some() {
            let idx = ps.withdraw_slot(p).ok_or(bad)?;
            return Ok(MoveStep::to_hand(p, idx, "withdraw"));
        }
        if args.len() == 3 && action[0] == "reorder" {
            let idx = args[2]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(bad)?;
            if idx >= ps.hand.len() || ps.hand_mask(p) & (1 << idx) == 0 {
                return Err(bad.into());
            }
            return Ok(MoveStep::to_hand(p, idx, "reorder"));
        }
        if args.len() != 5 {
            return Err(bad.into());
        }
        let coord = |v: &Value| v.as_i64().and_then(|n| i32::try_from(n).ok()).ok_or(bad);
        let at = (coord(&action[2])?, coord(&action[3])?);
        let i = DIRECTIONS
            .iter()
            .position(|&dir| action[4] == dir)
            .ok_or(bad)?;
        let step = MoveStep::drag(p, from, at, DIRECTIONS[i]);
        let map = self.deploy_map_for(ps, None);
        let occ = ps
            .board
            .iter()
            .find(|(k, _)| parse_key(k) == Some(at))
            .map(|(_, q)| q);
        let drag = Drag::new(ps, &self.gd, &map, self.state.round, p, from);
        let target = drag.target(at).ok_or(bad)?;
        if action[0] != step.op || drag.mask(target, occ) & (1 << i) == 0 {
            return Err(bad.into());
        }
        Ok(step)
    }
}
