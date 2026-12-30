//! A whole-board target takes the fewest player moves, checked on small boards against an exhaustive search over
//! the ordinary player moves.
use super::*;
use crate::{
    match_state::Phase,
    player::layout_moves::{Spot, SummonSpot},
};
use simcore_model::{grid::Tile, rng::Rng};
use std::collections::HashSet;

const FACINGS: [&str; 2] = ["RIGHT", "DOWN"];

/// Six tiles in two rows. "caller" owns two summons of one kind, placed in its attack range.
fn data() -> Arc<GameData> {
    Arc::new(GameData::new(
        Arc::new(json!({
            "chess":{
                "melee":{"tier":1,"visible":true,"position":"MELEE"},
                "ranged":{"tier":1,"visible":true,"position":"RANGED"},
                "high":{"tier":1,"visible":true,"position":"RANGED","rangedTilesOnly":true},
                "caller":{"tier":1,"visible":true,"position":"RANGED","tokens":["decoy"],
                          "rangeGrid":[[0,0],[0,1],[0,2],[1,0],[1,1],[1,2]]}
            },
            "tokens":{"decoy":{"kind":"summon","placeable":true,"position":"MELEE",
                               "ownerRange":true,"deployLimit":2}}
        })),
        "mode_multi_normal",
    ))
}

struct Case {
    game: Match,
    tiles: Vec<Tile>,
    spots: Vec<Spot>,
    summons: Vec<SummonSpot>,
}

fn pick<T: Copy>(rng: &mut Rng, of: &[T]) -> T {
    of[(rng.draw() * of.len() as f64) as usize]
}

/// Two random arrangements of the same roster. Both come from legal moves.
fn case(gd: &Arc<GameData>, rng: &mut Rng, summons: bool, full: bool) -> Case {
    let mut start = game(gd.clone());
    start.state.phase = Phase::Prep;
    start.players[0].deploy_cap_min = pick(rng, &[2, 3, 4]);
    let tiles: Vec<Tile> = (10..12).flat_map(|r| (4..7).map(move |c| (r, c))).collect();
    let mut overrides = serde_json::Map::new();
    for r in 9..=12 {
        for c in 2..=10 {
            let kind = match tiles.contains(&(r, c)) {
                true if rng.draw() < 0.25 => "ranged",
                true => "melee",
                false => "none",
            };
            overrides.insert(board::tile_key((r, c)), kind.into());
        }
    }
    start.players[0].tile_overrides = overrides.into();
    let mut roster = Vec::new();
    for i in 0..5 {
        let id = match i {
            0 if summons => "caller",
            _ => pick(rng, &["melee", "melee", "ranged", "high"]),
        };
        let p = chess(&mut start, id);
        roster.push(p.uid);
        start.players[0].hand[i] = Some(p);
    }
    let end = scatter(&start, rng, &tiles, &roster);
    let mut now = scatter(&start, rng, &tiles, &roster);
    if full {
        for i in 0..now.players[0].hand.len() {
            if now.players[0].hand[i].is_none() {
                let p = chess(&mut now, "melee");
                now.players[0].hand[i] = Some(p);
            }
        }
    }
    let mut spots = Vec::new();
    let mut tokens = Vec::new();
    for (key, p) in &end.players[0].board {
        let tile = board::parse_key(key).unwrap();
        let dir = *FACINGS.iter().find(|&&d| d == p.dir()).unwrap();
        match p.owner_uid {
            Some(owner) => tokens.push((owner, p.id.clone(), tile, dir)),
            None => spots.push((p.uid, tile, dir)),
        }
    }
    Case {
        game: now,
        tiles,
        spots,
        summons: tokens,
    }
}

fn scatter(start: &Match, rng: &mut Rng, tiles: &[Tile], roster: &[u64]) -> Match {
    let mut g = start.clone();
    let place = |g: &mut Match, uid: u64, rng: &mut Rng| {
        let (r, c) = pick(rng, tiles);
        if g.players[0]
            .board
            .iter()
            .all(|(k, _)| *k != board::tile_key((r, c)))
        {
            let action = json!(["deploy", uid, r, c, pick(rng, &FACINGS)]);
            if let Ok(step) = g.plan_move(0, &action) {
                g.play_moves(0, &[step]).unwrap();
            }
        }
    };
    for _ in 0..6 {
        let uid = pick(rng, roster);
        if g.players[0].hand.iter().flatten().any(|p| p.uid == uid) {
            place(&mut g, uid, rng);
        }
    }
    for _ in 0..3 {
        let stack = g.players[0].hand.iter().flatten();
        if let Some(uid) = stack
            .filter(|p| p.kind == PieceKind::Token)
            .map(|p| p.uid)
            .next()
        {
            place(&mut g, uid, rng);
        }
    }
    g
}

/// A piece as the target sees it: summons of one owner are alike, and so are operators of
/// one kind that the target leaves out.
type Who = (Option<u64>, u64, String);
type Cell = (Tile, Who, String);

impl Case {
    fn who(&self, p: &Piece) -> Who {
        let named = self.spots.iter().any(|s| s.0 == p.uid);
        match p.owner_uid {
            None if named => (None, p.uid, String::new()),
            // Its summons still tell one summoner from another.
            None if p.id == "caller" => (None, p.uid, p.id.clone()),
            owner => (owner, 0, p.id.clone()),
        }
    }

    fn layout(&self, g: &Match) -> Vec<Cell> {
        let mut rows: Vec<Cell> = g.players[0]
            .board
            .iter()
            .map(|(k, p)| (board::parse_key(k).unwrap(), self.who(p), p.dir().into()))
            .collect();
        rows.sort();
        rows
    }

    fn target(&self) -> Vec<Cell> {
        let mut rows: Vec<Cell> = self
            .spots
            .iter()
            .map(|&(uid, tile, dir)| (tile, (None, uid, String::new()), dir.into()))
            .chain(self.summons.iter().map(|(owner, id, tile, dir)| {
                (*tile, (Some(*owner), 0, id.clone()), (*dir).into())
            }))
            .collect();
        rows.sort();
        rows
    }

    /// Breadth first over every legal move, giving up beyond `limit` moves.
    fn fewest(&self, limit: usize) -> Option<usize> {
        let goal = self.target();
        let key = |g: &Match| {
            let hand = g.players[0].hand.iter().flatten();
            let mut hand: Vec<_> = hand.map(|p| (self.who(p), p.count())).collect();
            hand.sort();
            (self.layout(g), hand)
        };
        if self.layout(&self.game) == goal {
            return Some(0);
        }
        let mut seen = HashSet::from([key(&self.game)]);
        let mut edge = vec![self.game.clone()];
        for depth in 1..=limit {
            let mut next = Vec::new();
            for g in &edge {
                for action in self.moves(g) {
                    let Ok(step) = g.plan_move(0, &action) else {
                        continue;
                    };
                    let mut after = g.clone();
                    after.play_moves(0, &[step]).unwrap();
                    if self.layout(&after) == goal {
                        return Some(depth);
                    }
                    // One move places at most two pieces: the dragged one and the one it displaces.
                    if depth + self.away(&self.layout(&after)).div_ceil(2) <= limit
                        && seen.insert(key(&after))
                    {
                        next.push(after);
                    }
                }
            }
            edge = next;
        }
        None
    }

    /// Target cells not filled yet, and operators that still have to leave.
    fn away(&self, now: &[Cell]) -> usize {
        let goal = self.target();
        let leaving = |c: &&Cell| c.1.0.is_none() && self.spots.iter().all(|s| s.0 != c.1.1);
        goal.iter().filter(|c| !now.contains(c)).count() + now.iter().filter(leaving).count()
    }

    fn moves(&self, g: &Match) -> Vec<Value> {
        let ps = &g.players[0];
        let mut out = Vec::new();
        let board = ps
            .board
            .iter()
            .map(|(k, p)| (Some(board::parse_key(k).unwrap()), p));
        let hand = ps.hand.iter().flatten().map(|p| (None, p));
        let mut seen = HashSet::new();
        for (from, p) in board.chain(hand) {
            if !seen.insert((from, self.who(p))) {
                continue;
            }
            // Only a summoner's facing matters before the end, and spare reserves are alike.
            let facings = match self.spots.iter().find(|s| s.0 == p.uid) {
                _ if p.owner_uid.is_some() || p.id == "caller" => FACINGS.to_vec(),
                Some(s) => vec![s.2],
                None => vec!["RIGHT"],
            };
            for &(r, c) in &self.tiles {
                let op = match from {
                    None => "deploy",
                    Some(at) if at == (r, c) => "turn",
                    Some(_) => "move",
                };
                out.extend(facings.iter().map(|d| json!([op, p.uid, r, c, d])));
            }
            if from.is_some() {
                out.push(json!(["withdraw", p.uid]));
            }
        }
        out
    }
}

#[test]
fn operator_chains_preserve_reachability_and_stay_within_the_move_limit() {
    let gd = data();
    let mut rng = Rng(1);
    let mut solved = 0;
    let mut with_summons = 0;
    let mut duplicates = 0;
    let mut exchanges = 0;
    for i in 0..2048 {
        let c = case(&gd, &mut rng, i % 4 != 0, i % 2 == 0);
        let reference = c.game.pair_bound_plan(0, &c.spots, &c.summons);
        let plan = c.game.plan_moves_to(0, &c.spots, &c.summons);
        let Ok(reference) = reference else {
            assert!(plan.is_err(), "board {i}: expected an unreachable target");
            continue;
        };
        let plan = plan.unwrap_or_else(|e| panic!("board {i}: {e}"));
        assert!(
            plan.len() <= reference.len(),
            "board {i}: plan {plan:?} exceeds the move limit set by {reference:?}"
        );
        for steps in [&reference, &plan] {
            let mut g = c.game.clone();
            g.play_moves(0, steps).unwrap();
            assert_eq!(c.layout(&g), c.target(), "board {i}");
        }
        solved += 1;
        with_summons += usize::from(!c.summons.is_empty());
        let board = &c.game.players[0].board;
        let mut ids = HashSet::new();
        duplicates += usize::from(
            board
                .iter()
                .any(|(_, p)| p.owner_uid.is_none() && !ids.insert(&p.id)),
        );
        let at = |uid| board.iter().find(|(_, p)| p.uid == uid).map(|(key, _)| key);
        exchanges += usize::from(c.spots.iter().any(|&(uid, to, _)| {
            c.spots.iter().any(|&(other, back, _)| {
                uid != other
                    && at(uid) == Some(&board::tile_key(back))
                    && at(other) == Some(&board::tile_key(to))
            })
        }));
    }
    assert!(
        solved > 1000 && with_summons > 0 && duplicates > 0 && exchanges > 0,
        "{solved} solved, {with_summons} summons, {duplicates} duplicates, {exchanges} swaps"
    );
}

#[test]
fn small_layouts_take_the_fewest_moves() {
    let gd = data();
    for (summons, full, boards) in [
        (false, false, 40),
        (false, true, 40),
        (true, false, 16),
        (true, true, 16),
    ] {
        let mut rng = Rng(1);
        for i in 0..boards {
            let case = case(&gd, &mut rng, summons, full);
            let name = format!("board {i}, summons {summons}, full bench {full}");
            let plan = case.game.plan_moves_to(0, &case.spots, &case.summons);
            let Ok(steps) = plan else {
                assert_eq!(case.fewest(4), None, "{name}: refused {plan:?}");
                continue;
            };
            let mut g = case.game.clone();
            g.play_moves(0, &steps).unwrap();
            assert_eq!(case.layout(&g), case.target(), "{name}");
            let shorter = case.fewest(steps.len().saturating_sub(1));
            let shorter = shorter.filter(|&n| n < steps.len());
            assert_eq!(shorter, None, "{name}: {steps:?}");
        }
    }
}
