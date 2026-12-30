//! A target contains every deployed operator and summon. Plan on a clone, then
//! replay the resulting ordinary player actions. Summons are identified by
//! owner and token kind because deploying a stack creates new piece IDs.
use super::movement::Drag;
use crate::{
    board::{DeployMap, parse_key, tile_key},
    match_state::Match,
    player_state::{Piece, PieceKind, PlayerState},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use simcore_model::grid::Tile;
use std::collections::HashSet;

/// One operator of an arrangement: its uid, its tile, its facing.
pub type Spot = (u64, Tile, &'static str);

/// One summon of an arrangement: its owner's uid, its token id, its tile, its facing.
pub type SummonSpot = (u64, String, Tile, &'static str);

fn facing(dir: &str) -> Option<&'static str> {
    super::movement::DIRECTIONS.into_iter().find(|&d| d == dir)
}

/// One player move of an arrangement: `deploy` (bench to the board), `move` (on the board; onto another
/// operator's tile it swaps the two), `withdraw` (to bench slot `idx`), `turn` (on its tile).
/// `reorder` moves a piece to a chosen slot within the hand, without changing the board.
/// A summon's move also names its token id and its owner's uid (`token`, `owner`) to identify it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MoveStep {
    pub op: &'static str,
    pub uid: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub col: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idx: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<u64>,
}

impl MoveStep {
    /// The very same player action accepted by Flow::step, including the optional facing.
    pub fn action(&self) -> Value {
        match self.dir {
            Some(dir) => json!(["move", self.uid, self.target(), dir]),
            None => json!(["move", self.uid, self.target()]),
        }
    }

    fn target(&self) -> Value {
        match self.idx {
            Some(idx) => json!({"area": "hand", "idx": idx}),
            None => json!({"area": "board", "row": self.row, "col": self.col}),
        }
    }
}

impl Match {
    /// No placement while a command draft or personal choice covers the board. A reward only replaces the shop's goods.
    pub fn can_arrange(&self, seat: usize) -> bool {
        self.gate(seat).is_ok()
            && self.players[seat].command_drafts.is_empty()
            && self.players[seat].personal_choice.is_null()
    }

    /// Strict JSON form of a target board.
    pub fn plan_layout(&self, seat: usize, layout: &Value) -> Result<Vec<MoveStep>, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Layout {
            pieces: Vec<Operator>,
            summons: Vec<Summon>,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Operator {
            uid: u64,
            row: i32,
            col: i32,
            dir: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Summon {
            owner: u64,
            token: String,
            row: i32,
            col: i32,
            dir: String,
        }
        // Structs also deserialize from positional arrays. Only named fields are public.
        if !layout.is_object()
            || ["pieces", "summons"].into_iter().any(|key| {
                layout[key]
                    .as_array()
                    .is_none_or(|rows| rows.iter().any(|v| !v.is_object()))
            })
        {
            return Err("layout requires pieces and summons arrays of objects".into());
        }
        let target = Layout::deserialize(layout).map_err(|e| format!("layout: {e}"))?;
        let mut pieces = Vec::new();
        let mut summons = Vec::new();
        for p in target.pieces {
            pieces.push((
                p.uid,
                (p.row, p.col),
                facing(&p.dir).ok_or("invalid operator direction")?,
            ));
        }
        for p in target.summons {
            summons.push((
                p.owner,
                p.token,
                (p.row, p.col),
                facing(&p.dir).ok_or("invalid summon direction")?,
            ));
        }
        self.plan_moves_to(seat, &pieces, &summons)
    }

    /// Check a complete target without changing the seat, ownership or ready state.
    pub fn plan_moves_to(
        &self,
        seat: usize,
        spots: &[Spot],
        summons: &[SummonSpot],
    ) -> Result<Vec<MoveStep>, String> {
        if !self.can_arrange(seat) {
            return Err("arrangement: need an active prep seat without pending choices".into());
        }
        let mut tiles = HashSet::new();
        for (tile, dir) in spots
            .iter()
            .map(|s| (s.1, s.2))
            .chain(summons.iter().map(|s| (s.2, s.3)))
        {
            if !crate::board::in_field(tile) || facing(dir).is_none() || !tiles.insert(tile) {
                return Err("arrangement: invalid direction, repeated or out-of-field tile".into());
            }
        }
        self.check_operators(seat, spots)?;
        let mut best = self.clone().follow_rules(seat, spots, summons);
        // With a summoner, a different first move can free bench space and shorten the plan.
        let ps = &self.players[seat];
        let summoner = |p: &Piece| {
            ps.chess(&self.gd, &p.id).is_some_and(|rec| {
                let loadout = ps.loadout_for(&self.gd, rec);
                !ps.placeable_tokens(&self.gd, &p.id, &loadout).is_empty()
            })
        };
        let arriving = ps.hand.iter().chain(ps.visible_temp()).flatten();
        let arriving = arriving.filter(|p| spots.iter().any(|s| s.0 == p.uid));
        if !ps
            .board
            .iter()
            .map(|(_, p)| p)
            .chain(arriving)
            .any(summoner)
        {
            return best;
        }
        let now = Arrangement::read(self, seat, spots, summons);
        let least = now.least();
        if best.as_ref().is_ok_and(|b| b.len() <= least) {
            return best;
        }
        for first in now.openings() {
            let mut copy = self.clone();
            if copy.play_moves(seat, std::slice::from_ref(&first)).is_err() {
                continue;
            }
            if let Ok(rest) = copy.follow_rules(seat, spots, summons)
                && best.as_ref().map_or(true, |b| rest.len() + 1 < b.len())
            {
                let steps: Vec<_> = std::iter::once(first).chain(rest).collect();
                if steps.len() <= least {
                    return Ok(steps);
                }
                best = Ok(steps);
            }
        }
        best
    }

    fn follow_rules(
        mut self,
        seat: usize,
        spots: &[Spot],
        summons: &[SummonSpot],
    ) -> Result<Vec<MoveStep>, String> {
        let limit = 4 * (spots.len() + summons.len() + self.players[seat].board.len());
        let mut steps = Vec::new();
        while let Some(step) = Arrangement::read(&self, seat, spots, summons).next()? {
            if steps.len() > limit {
                return Err("arrangement: no order of moves reaches the layout".into());
            }
            self.play_moves(seat, std::slice::from_ref(&step))?;
            steps.push(step);
        }
        Ok(steps)
    }

    fn check_operators(&self, seat: usize, spots: &[Spot]) -> Result<(), String> {
        let ps = &self.players[seat];
        let mut uids = HashSet::new();
        for &(uid, _, _) in spots {
            if !uids.insert(uid) {
                return Err("arrangement: an operator is named twice".into());
            }
            let owned = ps
                .board
                .iter()
                .map(|(_, p)| p)
                .chain(ps.hand.iter().chain(ps.visible_temp()).flatten())
                .any(|p| p.uid == uid && p.kind == PieceKind::Chess);
            if !owned {
                return Err(format!("arrangement: {uid} is not the seat's operator"));
            }
        }
        let cap = usize::try_from(ps.deploy_cap(&self.gd)).unwrap_or(0);
        if spots.len() > cap {
            return Err(format!(
                "arrangement: {} operators, the board takes {cap}",
                spots.len()
            ));
        }
        Ok(())
    }

    /// Apply an ordered move list through the same parser as Flow::step.
    pub fn play_moves(&mut self, seat: usize, steps: &[MoveStep]) -> Result<(), String> {
        for step in steps {
            self.step_preparation(seat, &step.action())
                .map_err(|e| format!("arrangement: {} {}: {e}", step.op, step.uid))?;
        }
        Ok(())
    }
}

/// What still separates a seat from its target, read afresh before every step.
/// Operators keep their uid. Summons of one owner and kind are interchangeable,
/// so each target tile takes the one already there, then a stray, then the stack.
struct Arrangement<'a> {
    m: &'a Match,
    ps: &'a PlayerState,
    map: DeployMap,
    target: &'a [SummonSpot],
    operators: Vec<Goal<'a>>,
    summons: Vec<Goal<'a>>,
    /// On the board without a place in the target, in board order.
    leaving: Vec<(&'a Piece, Tile)>,
    missing: Option<&'a SummonSpot>,
}

/// A piece away from its target tile or facing. `from` is empty in the reserve.
#[derive(Clone, Copy)]
struct Goal<'a> {
    piece: &'a Piece,
    from: Option<Tile>,
    to: Tile,
    dir: &'static str,
}

impl<'a> Arrangement<'a> {
    fn read(m: &'a Match, seat: usize, spots: &[Spot], summons: &'a [SummonSpot]) -> Self {
        let ps = &m.players[seat];
        let board: Vec<(Tile, &Piece)> = ps
            .board
            .iter()
            .filter_map(|(key, p)| Some((parse_key(key)?, p)))
            .collect();
        let reserve = || ps.hand.iter().chain(ps.visible_temp()).flatten();
        let mut a = Self {
            m,
            ps,
            map: m.deploy_map_for(ps, None),
            target: summons,
            operators: Vec::new(),
            summons: Vec::new(),
            leaving: Vec::new(),
            missing: None,
        };
        let mut placed = HashSet::new();
        for &(uid, to, dir) in spots {
            let here = board.iter().find(|(_, p)| p.uid == uid);
            let Some(piece) = here
                .map(|&(_, p)| p)
                .or_else(|| reserve().find(|p| p.uid == uid))
            else {
                continue;
            };
            placed.insert(uid);
            a.operators.push(Goal {
                piece,
                from: here.map(|h| h.0),
                to,
                dir,
            });
        }
        let same = |p: &Piece, (owner, id, ..): &SummonSpot| {
            p.kind == PieceKind::Token && p.owner_uid == Some(*owner) && p.id == *id
        };
        let mut open = Vec::new();
        for s in summons {
            match board.iter().find(|&&(at, p)| at == s.2 && same(p, s)) {
                Some(&(at, piece)) => {
                    placed.insert(piece.uid);
                    a.summons.push(Goal {
                        piece,
                        from: Some(at),
                        to: at,
                        dir: s.3,
                    });
                }
                None => open.push(s),
            }
        }
        for s in open {
            let stray = board
                .iter()
                .find(|(_, p)| same(p, s) && !placed.contains(&p.uid));
            let from = stray.map(|h| h.0);
            match stray
                .map(|&(_, p)| p)
                .or_else(|| reserve().find(|p| same(p, s)))
            {
                Some(piece) => {
                    placed.insert(piece.uid);
                    a.summons.push(Goal {
                        piece,
                        from,
                        to: s.2,
                        dir: s.3,
                    });
                }
                None => a.missing = Some(s),
            }
        }
        for goals in [&mut a.operators, &mut a.summons] {
            goals.retain(|g| g.from != Some(g.to) || g.piece.dir() != g.dir);
        }
        a.leaving = board
            .into_iter()
            .filter(|(_, p)| !placed.contains(&p.uid))
            .map(|(at, p)| (p, at))
            .collect();
        a
    }

    /// Empty once the board matches the target.
    fn next(&self) -> Result<Option<MoveStep>, String> {
        if let Some(step) = self.pick() {
            return Ok(Some(step));
        }
        if let Some((owner, id, tile, _)) = self.missing {
            return Err(format!(
                "arrangement: summon {id} of {owner} for {tile:?} is not on the bench"
            ));
        }
        if let Some((p, _)) = self.leaving.first() {
            return Err(format!(
                "arrangement: {} cannot leave (the bench is full)",
                p.uid
            ));
        }
        if self.operators.is_empty() && self.summons.is_empty() {
            return Ok(None);
        }
        Err("arrangement: no order of moves reaches the layout".into())
    }

    /// The first rule that applies. A drag can set only the dragged piece's facing,
    /// and the one it displaces keeps its own, so the order decides who must turn later.
    fn pick(&self) -> Option<MoveStep> {
        // More operators to cover than newcomers to do it.
        if self.stuck().count() > self.newcomers().count()
            && let Some(step) = self.lend()
        {
            return Some(step);
        }
        // One of them has to walk back. A summoner still to come would fill the free slot.
        if self.departing().count() > self.newcomers().count()
            && let aside = self
                .departing()
                .filter(|l| self.goals().all(|g| g.to != l.1))
            && let Some(step) = self.withdraw_any(aside.map(|l| l.0))
        {
            return Some(step);
        }
        self.straight_home()
            .or_else(|| self.hand_over())
            .map(|g| g.drag())
            .or_else(|| self.send_back())
            .or_else(|| self.exchange().or_else(|| self.settle()).map(|g| g.drag()))
            .or_else(|| self.withdraw_any(self.leaving.iter().map(|l| l.0)))
            .or_else(|| self.give_way())
    }

    /// One move settles at most two pieces: the dragged one and the one it displaces.
    fn least(&self) -> usize {
        let pairs = (self.goals().count() + self.departing().count()).div_ceil(2);
        // A chain of n operators takes n drags. A cycle takes n - 1 swaps. Each turn costs one move.
        // Withdrawing an owner can recall several summons at once.
        let mut moves = self.operators.len();
        let mut links: Vec<_> = self.away().map(|g| (g.from.unwrap(), g.to)).collect();
        while let Some((start, mut to)) = links.pop() {
            while let Some(i) = links.iter().position(|&(from, _)| from == to) {
                to = links.swap_remove(i).1;
            }
            if to == start {
                moves -= 1;
            }
        }
        pairs.max(moves)
    }

    /// Any piece that is not home yet to a tile that must change hands, to one spare tile or
    /// to the bench. Only the facings of the target matter, the others turn again later.
    fn openings(&self) -> Vec<MoveStep> {
        let wanted: Vec<_> = self
            .goals()
            .map(|g| g.to)
            .chain(self.leaving.iter().map(|&(_, at)| at))
            .collect();
        let passing = |piece, from| Goal {
            piece,
            from,
            to: (0, 0),
            dir: super::movement::DIRECTIONS[0],
        };
        let departing = self.leaving.iter().map(|&(p, at)| passing(p, Some(at)));
        let stacks = self.ps.hand.iter().flatten();
        let stacks = stacks.filter(|p| p.kind == PieceKind::Token);
        let pieces = self
            .goals()
            .copied()
            .chain(departing)
            .chain(stacks.map(|p| passing(p, None)));
        let mut steps = Vec::new();
        for g in pieces {
            let free = |&to: &Tile| self.occupant(to).is_none() && !wanted.contains(&to);
            let mut spare = self
                .map
                .iter()
                .map(|&(to, _)| to)
                .filter(free)
                .map(|to| Goal { to, ..g });
            let drags = wanted.iter().map(|&to| Goal { to, ..g });
            let drags = drags.filter(|d| d.from != Some(d.to) || d.to == g.to);
            steps.extend(drags.filter(|d| self.fits(d)).map(|d| d.drag()));
            steps.extend(spare.find(|d| self.fits(d)).map(|d| d.drag()));
        }
        let board = self.ps.board.iter().map(|(_, p)| p);
        steps.extend(board.filter_map(|p| self.withdraw_any([p])));
        steps
    }

    fn goals(&self) -> impl Iterator<Item = &Goal<'a>> {
        self.operators.iter().chain(&self.summons)
    }

    fn away(&self) -> impl Iterator<Item = &Goal<'a>> {
        self.operators
            .iter()
            .filter(|g| g.from.is_some_and(|at| at != g.to))
    }

    fn newcomers(&self) -> impl Iterator<Item = &Goal<'a>> {
        self.operators.iter().filter(|g| g.from.is_none())
    }

    fn departing(&self) -> impl Iterator<Item = &(&'a Piece, Tile)> {
        self.leaving
            .iter()
            .filter(|(p, _)| p.kind == PieceKind::Chess)
    }

    fn is_leaving(&self, p: &Piece) -> bool {
        self.leaving.iter().any(|(q, _)| q.uid == p.uid)
    }

    /// Onto a free tile, or from the bench onto a piece that has to go anyway.
    fn straight_home(&self) -> Option<Goal<'a>> {
        // A summon with no room on the bench would be lost once its owner moves out of range.
        let summon = self
            .summons
            .iter()
            .filter(|g| g.from.is_some_and(|at| at != g.to))
            .filter(|g| self.ps.withdraw_slot(g.piece).is_none());
        summon
            .chain(self.away())
            .find(|g| self.occupant(g.to).is_none() && self.fits(g))
            .or_else(|| {
                self.newcomers().find(|g| {
                    self.occupant(g.to)
                        .is_some_and(|q| self.is_leaving(q) || q.kind == PieceKind::Token)
                        && self.fits(g)
                })
            })
            .copied()
    }

    /// A departing piece holds the tile of a fielded one, and the tiles vacated in turn end
    /// at a newcomer. Pass the departing piece along to it. Where the terrain does not allow
    /// that, let the newcomer cover it, or send home the newcomer first: the operator it
    /// displaces then returns from the bench as a newcomer itself.
    fn hand_over(&self) -> Option<Goal<'a>> {
        let chains: Vec<_> = self
            .goals()
            .filter(|g| g.from.is_some())
            .filter(|g| self.occupant(g.to).is_some_and(|q| self.is_leaving(q)))
            .filter_map(|g| Some((*g, *self.newcomer_behind(g)?)))
            .collect();
        let pass = chains.iter().map(|&(g, _)| g);
        let cover = chains.iter().map(|&(g, n)| Goal { to: g.to, ..n });
        let home = chains.iter().map(|&(_, n)| n);
        pass.chain(cover).chain(home).find(|g| self.fits(g))
    }

    /// Newcomers deploy and departing operators leave. A full bench takes nobody back
    /// except in exchange, so there a newcomer covers a departing operator first.
    fn send_back(&self) -> Option<MoveStep> {
        let cover = self
            .stuck()
            .flat_map(|&(_, to)| self.newcomers().map(move |n| Goal { to, ..*n }))
            .find(|g| self.fits(g));
        let deploy = || {
            self.newcomers()
                .find(|g| self.occupant(g.to).is_none() && self.fits(g))
                .copied()
        };
        if let Some(g) = cover.or_else(deploy) {
            return Some(g.drag());
        }
        self.withdraw_any(self.departing().map(|d| d.0))
            .or_else(|| self.lend())
    }

    /// Departing operators a full bench cannot take, not even into the slot of their own stack.
    fn stuck(&self) -> impl Iterator<Item = &(&'a Piece, Tile)> {
        self.departing()
            .filter(|(p, _)| self.ps.withdraw_slot(p).is_none())
    }

    /// A summoner that stays can take the slot of its own stack, to cover a departing operator
    /// from there. One that has to move anyway goes first.
    fn lend(&self) -> Option<MoveStep> {
        let &(_, at) = self.stuck().next()?;
        let board = self.ps.board.iter().map(|(_, p)| p);
        // Its summons would come back to a full bench.
        let needed = |p: &Piece| self.target.iter().any(|s| s.0 == p.uid);
        self.withdraw_any(
            self.away()
                .map(|g| g.piece)
                .chain(board.clone())
                .filter(|p| p.kind == PieceKind::Chess && !self.is_leaving(p))
                .filter(|p| !needed(p) && self.may_stand(p, at)),
        )
    }

    /// Home by displacing whoever is not home yet, turns, then summons. These follow their
    /// owners, whose own moves may already have brought a departing one back.
    fn settle(&self) -> Option<Goal<'a>> {
        let onto = |kind: PieceKind| {
            self.away()
                .find(|g| self.occupant(g.to).is_some_and(|q| q.kind == kind) && self.fits(g))
        };
        let turn = || {
            self.operators
                .iter()
                .find(|g| g.from == Some(g.to) && self.fits(g))
        };
        let summon = || {
            self.summons
                .iter()
                .find(|g| (g.from == Some(g.to) || self.occupant(g.to).is_none()) && self.fits(g))
        };
        onto(PieceKind::Token)
            .or_else(turn)
            .or_else(summon)
            .or_else(|| onto(PieceKind::Chess))
            .copied()
    }

    /// No direct order is left. Give way through the bench or a spare tile.
    fn give_way(&self) -> Option<MoveStep> {
        let summons = self.summons.iter().filter(|g| g.from.is_some());
        let spare = |wanted: bool| {
            self.away()
                .flat_map(|g| self.map.iter().map(move |&(to, _)| Goal { to, ..*g }))
                .filter(|g| self.occupant(g.to).is_none())
                .filter(|g| self.goals().any(|h| h.to == g.to) == wanted)
                .find(|g| self.fits(g))
                .map(|g| g.drag())
        };
        self.withdraw_any(summons.map(|g| g.piece))
            .or_else(|| spare(false))
            .or_else(|| spare(true))
            .or_else(|| self.withdraw_any(self.away().map(|g| g.piece)))
            .or_else(|| self.newcomers().find(|g| self.fits(g)).map(Goal::drag))
    }

    /// Follow who takes each vacated tile, starting with the one `g` leaves.
    fn newcomer_behind(&self, g: &Goal) -> Option<&Goal<'a>> {
        let mut tile = g.from?;
        for _ in 0..self.operators.len() + self.summons.len() {
            let next = self.goals().find(|n| n.to == tile)?;
            match next.from {
                Some(from) if from == next.to => return None,
                Some(from) => tile = from,
                None if next.piece.kind == PieceKind::Chess => return Some(next),
                None => return None,
            }
        }
        None
    }

    /// Fielded pieces holding each other's tiles. One drag brings one of them home, and the
    /// last arrives without a drag, so it should be one that already faces the right way.
    fn exchange(&self) -> Option<Goal<'a>> {
        let mut best = None;
        for start in self.goals() {
            let mut ring: Vec<(Goal, Tile)> = Vec::new();
            let mut g = *start;
            while let Some(from) = g.from.filter(|&t| t != g.to)
                && ring.iter().all(|(q, _)| q.piece.uid != g.piece.uid)
            {
                ring.push((g, from));
                let Some(next) = self.goals().find(|n| n.from == Some(g.to)) else {
                    break;
                };
                g = *next;
            }
            // `start` is the one to arrive last.
            if ring.len() < 2 || g.piece.uid != start.piece.uid {
                continue;
            }
            // A summoner's own drag could leave one of its summons in the ring out of range.
            let summoner = ring
                .iter()
                .any(|(q, _)| q.piece.owner_uid == Some(start.piece.uid));
            let cost = (start.piece.dir() != start.dir, !summoner);
            if best.as_ref().is_none_or(|&(least, _)| cost < least)
                && let Some(first) = self.unwind(&ring)
            {
                best = Some((cost, first));
            }
        }
        best.map(|(_, g)| g)
    }

    /// The first drag that lets everyone but `ring[0]` go home in turn. Each one displaces
    /// its successor onto the tile it leaves, which has to suit the successor.
    fn unwind(&self, ring: &[(Goal<'a>, Tile)]) -> Option<Goal<'a>> {
        (1..ring.len()).find_map(|i| {
            let (g, from) = ring[i];
            let j = (i + 1) % ring.len();
            if !self.may_stand(ring[j].0.piece, from) {
                return None;
            }
            let mut rest = ring.to_vec();
            rest[j].1 = from;
            rest.remove(i);
            (rest.len() == 1 || self.unwind(&rest).is_some()).then_some(g)
        })
    }

    fn occupant(&self, tile: Tile) -> Option<&'a Piece> {
        let key = tile_key(tile);
        let cell = self.ps.board.iter().find(|(k, _)| *k == key);
        cell.map(|(_, p)| p)
    }

    fn may_stand(&self, p: &Piece, tile: Tile) -> bool {
        self.ps
            .legal(&self.m.gd, &self.map, self.m.state.round, p, tile, None)
    }

    /// The same checks as a single move.
    fn fits(&self, g: &Goal) -> bool {
        let round = self.m.state.round;
        let drag = Drag::new(self.ps, &self.m.gd, &self.map, round, g.piece, g.from);
        drag.target(g.to)
            .is_some_and(|cell| drag.landing(cell, self.occupant(g.to)).is_ok())
    }

    fn withdraw_any<'p>(&self, pieces: impl IntoIterator<Item = &'p Piece>) -> Option<MoveStep> {
        pieces.into_iter().find_map(|p| {
            let idx = self.ps.withdraw_slot(p)?;
            Some(MoveStep::to_hand(p, idx, "withdraw"))
        })
    }
}

impl Goal<'_> {
    fn drag(&self) -> MoveStep {
        MoveStep::drag(self.piece, self.from, self.to, self.dir)
    }
}

#[cfg(test)]
impl Match {
    // Search the possible first moves using the bound of two placements per drag.
    pub(crate) fn pair_bound_plan(
        &self,
        seat: usize,
        spots: &[Spot],
        summons: &[SummonSpot],
    ) -> Result<Vec<MoveStep>, String> {
        let mut best = self.pair_bound_steps(seat, spots, summons);
        let ps = &self.players[seat];
        let summoner = |p: &Piece| {
            ps.chess(&self.gd, &p.id).is_some_and(|rec| {
                let loadout = ps.loadout_for(&self.gd, rec);
                !ps.placeable_tokens(&self.gd, &p.id, &loadout).is_empty()
            })
        };
        let arriving = ps.hand.iter().chain(ps.visible_temp()).flatten();
        let arriving = arriving.filter(|p| spots.iter().any(|s| s.0 == p.uid));
        if !ps
            .board
            .iter()
            .map(|(_, p)| p)
            .chain(arriving)
            .any(summoner)
        {
            return best;
        }
        let now = Arrangement::read(self, seat, spots, summons);
        let least = (now.goals().count() + now.departing().count()).div_ceil(2);
        for first in now.openings() {
            if best.as_ref().is_ok_and(|b| b.len() <= least) {
                break;
            }
            let mut copy = self.clone();
            if copy.play_moves(seat, std::slice::from_ref(&first)).is_err() {
                continue;
            }
            if let Ok(rest) = copy.pair_bound_steps(seat, spots, summons)
                && best.as_ref().map_or(true, |b| rest.len() + 1 < b.len())
            {
                best = Ok(std::iter::once(first).chain(rest).collect());
            }
        }
        best
    }

    fn pair_bound_steps(
        &self,
        seat: usize,
        spots: &[Spot],
        summons: &[SummonSpot],
    ) -> Result<Vec<MoveStep>, String> {
        let limit = 4 * (spots.len() + summons.len() + self.players[seat].board.len());
        let mut copy = self.clone();
        let mut steps = Vec::new();
        while let Some(step) = Arrangement::read(&copy, seat, spots, summons).next()? {
            if steps.len() > limit {
                return Err("arrangement: no order of moves reaches the layout".into());
            }
            copy.play_moves(seat, std::slice::from_ref(&step))?;
            steps.push(step);
        }
        Ok(steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gamedata::GameData,
        match_state::{MatchOptions, Phase},
        player_state::Seat,
    };
    use std::sync::Arc;

    #[test]
    fn identical_operators_cannot_exchange_summons_without_player_moves() {
        let data = Arc::new(GameData::new(
            Arc::new(json!({
                "chess":{"owner":{"tier":1,"visible":true,"position":"MELEE"}},
                "tokens":{"token":{"position":"MELEE"}}
            })),
            "mode_multi_normal",
        ));
        let seat = Seat::from_account(0, &json!({})).unwrap();
        let mut game = Match::new(data, MatchOptions::default(), vec![seat]).unwrap();
        game.state.phase = Phase::Prep;
        game.players[0].deploy_cap_min = 2;
        let a = game.state.new_piece(PieceKind::Chess, "owner");
        let b = game.state.new_piece(PieceKind::Chess, "owner");
        let (left, right) = (a.uid, b.uid);
        let mut token = game.state.new_piece(PieceKind::Token, "token");
        token.owner_uid = Some(left);
        game.players[0].board = vec![
            ("10,4".into(), a),
            ("10,6".into(), b),
            ("10,5".into(), token),
        ];
        let operators = [(left, (10, 4), "RIGHT"), (right, (10, 6), "RIGHT")];
        let target = [(right, "token".to_owned(), (10, 5), "RIGHT")];
        assert!(game.plan_moves_to(0, &operators, &target).is_err());
        let mut spare = game.state.new_piece(PieceKind::Token, "token");
        spare.owner_uid = Some(right);
        game.players[0].hand[0] = Some(spare);
        let steps = game.plan_moves_to(0, &operators, &target).unwrap();
        assert_eq!(game.players[0].board[2].1.owner_uid, Some(left));
        assert_eq!(
            steps.iter().map(|s| s.owner).collect::<Vec<_>>(),
            [Some(left), Some(right)]
        );
        game.play_moves(0, &steps).unwrap();
        assert!(
            game.plan_moves_to(0, &operators, &target)
                .unwrap()
                .is_empty()
        );
        assert!(
            game.players[0]
                .board
                .iter()
                .any(|(tile, p)| tile == "10,5" && p.owner_uid == Some(right))
        );
    }
}
