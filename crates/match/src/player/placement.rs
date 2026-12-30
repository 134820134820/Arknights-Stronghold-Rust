use super::{
    common::TEMP_SIZE,
    movement::Drag,
    pieces::{Area, Location, Stow, grant_fielded_tokens, grant_tokens_for},
};
use crate::{
    array,
    board::{self, DeployMap, Position, free_slot, parse_key, tile_key},
    flow::infra::EffectEvent,
    gamedata::GameData,
    int,
    match_state::{Match, MatchState},
    number,
    player_state::{Piece, PieceKind, PlayerState},
    truthy,
};
use serde_json::Value;
use simcore_model::grid::Tile;

#[derive(Debug, PartialEq, Eq)]
pub struct MoveError(pub &'static str, pub Option<&'static str>);

impl std::fmt::Display for MoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)?;
        if let Some(detail) = self.1 {
            write!(f, ": {detail}")?;
        }
        Ok(())
    }
}
const BAD_TILE: MoveError = MoveError("BAD_TILE", None);
const BAD_TARGET: MoveError = MoveError("BAD_TARGET", None);
const HAND_FULL: MoveError = MoveError("HAND_FULL", None);
pub type MoveResult = Result<(), MoveError>;

pub struct OwnerAt<'a> {
    pub tile: Tile,
    pub piece: &'a Piece,
    pub dir: &'a str,
}

impl MatchState {
    pub fn prep_gate(&self, ps: &PlayerState) -> MoveResult {
        if !ps.alive {
            return Err(MoveError("ELIMINATED", None));
        }
        if !self.is_prep() {
            return Err(MoveError("WRONG_PHASE", None));
        }
        if ps.ready {
            return Err(MoveError("WRONG_PHASE", Some("ready")));
        }
        Ok(())
    }
}

/// Compute the piece's terrain and summoner footprint once when scanning a board.
pub(crate) struct Reach {
    position: Position,
    range: Option<Vec<Tile>>,
    excluded: Option<Vec<Tile>>,
}

impl Reach {
    pub(crate) fn allows(&self, ps: &PlayerState, map: &DeployMap, round: i32, at: Tile) -> bool {
        board::can_place(map, self.position, at)
            && !ps.deployment_blocked(round, at)
            && self.in_range(at)
    }

    pub(super) fn allows_visible(&self, at: Tile, terrain: Position) -> bool {
        self.position.tile_types().contains(&terrain) && self.in_range(at)
    }

    fn in_range(&self, at: Tile) -> bool {
        self.range.as_ref().is_none_or(|r| r.contains(&at))
            && self.excluded.as_ref().is_none_or(|r| !r.contains(&at))
    }
}

impl PlayerState {
    pub(super) fn reach(&self, gd: &GameData, p: &Piece, owner: Option<&OwnerAt<'_>>) -> Reach {
        Reach {
            position: self.placement_of(gd, p),
            range: self.summon_range(gd, p, owner),
            excluded: self.summon_excluded(gd, p, owner),
        }
    }

    pub fn placement_of(&self, gd: &GameData, p: &Piece) -> Position {
        if p.kind == PieceKind::Token {
            return board::position_class(self.token(gd, &p.id).unwrap_or(&Value::Null));
        }
        let rec = self.chess(gd, &p.id).unwrap_or(&Value::Null);
        let field = self.field_record(gd, rec);
        board::place_class(rec, Some(&field))
    }

    pub fn legal(
        &self,
        gd: &GameData,
        map: &DeployMap,
        round: i32,
        p: &Piece,
        at: Tile,
        owner: Option<&OwnerAt<'_>>,
    ) -> bool {
        self.reach(gd, p, owner).allows(self, map, round, at)
    }

    /// A chest stands there. The terrain under it is as it was.
    pub fn deployment_blocked(&self, round: i32, at: Tile) -> bool {
        self.command_marks.iter().any(|m| {
            m["enemyId"] == "enemy_9038_achest"
                && m["row"] == at.0
                && m["col"] == at.1
                && (truthy(&m["persistent"]) || m["round"] == round)
        })
    }

    pub fn summon_range(
        &self,
        gd: &GameData,
        p: &Piece,
        owner: Option<&OwnerAt<'_>>,
    ) -> Option<Vec<Tile>> {
        if p.kind != PieceKind::Token {
            return None;
        }
        // Jessica's shield goes on one of her four adjacent tiles, whatever her skill and module.
        const SHIELD: &str = "token_10032_jesca2_jckshd";
        const ADJACENT: [Tile; 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];
        let grid = (p.id == SHIELD).then_some(ADJACENT.as_slice());
        if grid.is_none()
            && self
                .token(gd, &p.id)
                .is_none_or(|r| r["ownerRange"] != true)
        {
            return None;
        }
        self.owner_range_of(gd, p, owner, grid)
    }

    pub fn summon_excluded(
        &self,
        gd: &GameData,
        p: &Piece,
        owner: Option<&OwnerAt<'_>>,
    ) -> Option<Vec<Tile>> {
        if p.kind != PieceKind::Token
            || self
                .token(gd, &p.id)
                .is_none_or(|t| t["ownerRangeOutside"] != true)
        {
            return None;
        }
        self.owner_range_of(gd, p, owner, None)
    }

    fn owner_range_of(
        &self,
        gd: &GameData,
        p: &Piece,
        owner: Option<&OwnerAt<'_>>,
        fixed: Option<&[Tile]>,
    ) -> Option<Vec<Tile>> {
        let current;
        let owner = if let Some(owner) = owner {
            owner
        } else {
            let (key, holder) = self
                .board
                .iter()
                .find(|(_, h)| Some(h.uid) == p.owner_uid && h.kind == PieceKind::Chess)?;
            current = OwnerAt {
                tile: parse_key(key)?,
                piece: holder,
                dir: holder.dir(),
            };
            &current
        };
        let rec = self.chess(gd, &owner.piece.id)?;
        let field = self.field_record(gd, rec);
        let grid;
        let cells = match fixed {
            Some(cells) => cells,
            None => {
                grid = attack_range_grid(&field, &self.loadout_for(gd, rec));
                &grid
            }
        };
        Some(board::owner_range_keys(cells, owner.tile, owner.dir))
    }

    /// A summon that may no longer stand where it is rejoins its stack or takes a free hand slot. With neither it
    /// leaves the field, and `grant_fielded_tokens` hands it out again once a slot frees up. The hidden overflow
    /// never holds summons.
    pub(crate) fn recall_token(&mut self, p: Piece, prep: bool) {
        let _ = self.return_token(p, None, false, prep);
    }

    pub(crate) fn return_token(
        &mut self,
        mut p: Piece,
        prefer: Option<Location>,
        allow_temp: bool,
        prep: bool,
    ) -> Result<(), Piece> {
        if let Some(stack) = self
            .hand
            .iter_mut()
            .chain(&mut self.temp)
            .flatten()
            .find(|s| s.kind == PieceKind::Token && s.owner_uid == p.owner_uid && s.id == p.id)
        {
            stack.count = Some(stack.count() + p.count());
            return Ok(());
        }
        p.count = Some(p.count());
        let prefer_idx = hand_index(prefer.map(|l| l.area));
        self.stow(
            p,
            prep,
            Stow {
                allow_temp,
                prefer_idx,
            },
        )
        .map(|_| ())
    }

    fn put_back(&mut self, loc: Location, piece: Piece, prep: bool) {
        let _ = self.stow(
            piece,
            prep,
            Stow {
                prefer_idx: hand_index(Some(loc.area)),
                ..Stow::default()
            },
        );
    }

    pub(crate) fn lift_out_of_range(&mut self, gd: &GameData, prep: bool) -> usize {
        let uids: Vec<_> = self
            .board
            .iter()
            .filter(|(k, p)| {
                p.kind == PieceKind::Token
                    && parse_key(k).is_some_and(|t| {
                        self.summon_range(gd, p, None)
                            .is_some_and(|r| !r.contains(&t))
                            || self
                                .summon_excluded(gd, p, None)
                                .is_some_and(|r| r.contains(&t))
                    })
            })
            .map(|(_, p)| p.uid)
            .collect();
        for &uid in &uids {
            if let Some(p) = self.find(uid).and_then(|l| self.detach(l)) {
                self.recall_token(p, prep);
            }
        }
        uids.len()
    }

    pub(crate) fn set_board(&mut self, key: String, piece: Piece) {
        if let Some((_, p)) = self.board.iter_mut().find(|(k, _)| k == &key) {
            *p = piece;
        } else {
            self.board.push((key, piece));
        }
    }
}

fn hand_index(area: Option<Area>) -> Option<usize> {
    match area {
        Some(Area::Hand(i)) => Some(i),
        _ => None,
    }
}

/// The attack range with the selected skill and module.
pub(crate) fn attack_range_grid(rec: &Value, lo: &Value) -> Vec<Tile> {
    let skill = array(&rec["skills"])
        .iter()
        .find(|s| s["index"] == lo["skillIndex"])
        .unwrap_or(&rec["skill"]);
    let module = array(&rec["modules"])
        .iter()
        .find(|m| m["uniEquipId"] == lo["moduleId"]);
    let trait_rec = if lo["moduleId"] == rec["module"]["id"] {
        &rec["trait"]
    } else {
        module
            .map(|m| &m["traitOverride"])
            .filter(|m| !m.is_null())
            .or(rec.get("traitBase"))
            .unwrap_or(&rec["trait"])
    };
    let text = |v: &Value, s: &str| v.as_str().is_some_and(|v| v.contains(s));
    let mut grid = &rec["rangeGrid"];
    if !array(&skill["rangeGrid"]).is_empty()
        && (skill["passiveRange"] == true || text(&skill["desc"], "被动效果：攻击范围扩大"))
    {
        grid = &skill["rangeGrid"];
    } else if rec["isGolden"] == true
        && (trait_rec["rangeExpand"] == true || text(&trait_rec["moduleDesc"], "攻击范围扩大"))
        && let Some(m) = module
        && let Some(t) = array(&m["talentChanges"])
            .iter()
            .find(|t| t["talentIndex"] == -1 && !array(&t["rangeGrid"]).is_empty())
    {
        grid = &t["rangeGrid"];
    }
    let mut cells: Vec<_> = array(grid)
        .iter()
        .filter_map(|v| Some((int(&v[0])?, int(&v[1])?)))
        .collect();
    if trait_rec["modeOnly"] != true && !text(&trait_rec["moduleDesc"], "集成战略") {
        let extend = number(&trait_rec["bb"]["ability_range_forward_extend"]).floor() as i32;
        if extend > 0 {
            let mut max_by_row: Vec<(i32, i32)> = Vec::new();
            for &(r, c) in &cells {
                if let Some((_, max)) = max_by_row.iter_mut().find(|(row, _)| *row == r) {
                    *max = (*max).max(c);
                } else {
                    max_by_row.push((r, c));
                }
            }
            for (r, c) in max_by_row {
                cells.extend((1..=extend.min(21)).map(|n| (r, c + n)));
            }
        }
    }
    cells
}

impl Match {
    pub fn move_piece(
        &mut self,
        seat: usize,
        uid: u64,
        to: &Value,
        dir: Option<&Value>,
    ) -> MoveResult {
        let ps = self.players.get(seat).ok_or(BAD_TARGET)?;
        self.state.prep_gate(ps)?;
        let loc = ps
            .find(uid)
            .filter(|l| l.item_index.is_none())
            .ok_or(BAD_TARGET)?;
        let map = self.deploy_map_for(ps, None);
        let p = ps.piece_at(loc).unwrap().clone();
        let mut events = Vec::new();
        let mut mv = Placement {
            gd: &self.gd,
            state: &mut self.state,
            ps: &mut self.players[seat],
            map: &map,
            events: &mut events,
        };
        let result = match to["area"].as_str() {
            Some("board") => {
                if p.kind == PieceKind::Item {
                    return Err(MoveError(
                        "BAD_TARGET",
                        Some("use equip to give the item to a chess piece"),
                    ));
                }
                let direction = dir.or_else(|| to.get("dir"));
                let dir = board::parse_dir(direction.unwrap_or(&Value::Null))
                    .ok_or(MoveError("BAD_TARGET", Some("bad dir")))?;
                let tile = int(&to["row"])
                    .zip(int(&to["col"]))
                    .filter(|&at| board::in_field(at))
                    .ok_or(BAD_TILE)?;
                mv.drop_on_board(loc, p, tile, dir)
            }
            Some("hand") => {
                if p.kind == PieceKind::Item {
                    return Err(BAD_TILE);
                }
                let idx = index(&to["idx"], mv.ps.hand.len()).ok_or(BAD_TARGET)?;
                mv.move_to_hand(loc, p, idx)
            }
            Some("temp") => {
                if p.kind != PieceKind::Item {
                    return Err(BAD_TILE);
                }
                let idx = index(&to["idx"], TEMP_SIZE).ok_or(BAD_TARGET)?;
                mv.move_to_equipment(loc, p, idx)
            }
            _ => Err(BAD_TARGET),
        };
        self.sync_command(seat);
        self.dispatch_queued(seat, events);
        result
    }
}

fn index(v: &Value, size: usize) -> Option<usize> {
    usize::try_from(int(v)?).ok().filter(|&i| i < size)
}

struct Placement<'a> {
    gd: &'a GameData,
    state: &'a mut MatchState,
    ps: &'a mut PlayerState,
    map: &'a DeployMap,
    events: &'a mut Vec<EffectEvent>,
}
impl Placement<'_> {
    fn legal(&self, p: &Piece, at: Tile, owner: Option<&OwnerAt<'_>>) -> bool {
        self.ps
            .legal(self.gd, self.map, self.state.round, p, at, owner)
    }
    fn at(&self, key: &str) -> Option<Piece> {
        self.ps
            .board
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, p)| p.clone())
    }
    fn recompute(&mut self) {
        self.ps.recompute(self.gd, self.state, self.events);
        if self.state.is_prep() {
            grant_fielded_tokens(self.gd, self.state, self.ps);
        }
    }
    fn grant(&mut self, p: &Piece) {
        grant_tokens_for(self.gd, self.state, self.ps, p);
    }

    fn drop_on_board(&mut self, loc: Location, p: Piece, at: Tile, dir: &str) -> MoveResult {
        let key = tile_key(at);
        let occ = self.at(&key);
        let from = match loc.area {
            Area::Board(i) => Some(parse_key(&self.ps.board[i].0).ok_or(BAD_TILE)?),
            _ => None,
        };
        let drag = Drag::new(self.ps, self.gd, self.map, self.state.round, &p, from);
        let target = drag.target(at).ok_or(BAD_TILE)?;
        drag.landing(target, occ.as_ref())?;
        if from != Some(at) {
            if let Area::Board(i) = loc.area {
                // Summons stay in legal positions. Check ranges once, after *both*
                // sides of a swap reach their new tiles.
                let mut actor = p;
                actor.dir = Some(dir.into());
                if let Some(q) = occ {
                    if q.kind == PieceKind::Token && q.owner_uid == Some(actor.uid) {
                        // The owner's former terrain need not suit this token.
                        self.ps.invalidate_deploy_map();
                    }
                    self.ps.board[i].1 = q;
                } else {
                    self.ps.detach(loc);
                }
                self.ps.set_board(key, actor);
                self.recompute();
            } else if p.kind == PieceKind::Token {
                self.deploy_token(loc, p, key, dir);
            } else {
                self.deploy_chess(loc, p, key, occ, dir);
            }
            return Ok(());
        }
        if p.dir() == dir {
            return Ok(());
        }
        self.ps.piece_at_mut(loc).unwrap().dir = Some(dir.into());
        self.recompute();
        Ok(())
    }

    fn deploy_chess(
        &mut self,
        loc: Location,
        mut p: Piece,
        key: String,
        occ: Option<Piece>,
        dir: &str,
    ) {
        let prep = self.state.is_prep();
        p.dir = Some(dir.into());
        self.ps.detach(loc);
        if let Some(q) = occ {
            let at = self.ps.find(q.uid).unwrap();
            self.ps.detach(at);
            if q.kind == PieceKind::Chess {
                self.ps.remove_tokens_of(q.uid);
                self.ps.put_back(loc, q, prep);
            } else {
                let _ = self.ps.return_token(q, Some(loc), true, prep);
            }
        }
        self.ps.set_board(key, p.clone());
        self.grant(&p);
        self.recompute();
    }

    fn deploy_token(&mut self, loc: Location, mut p: Piece, key: String, dir: &str) {
        if p.count() > 1 {
            self.ps.piece_at_mut(loc).unwrap().count = Some(p.count() - 1);
            let mut one = self.state.new_piece(PieceKind::Token, p.id);
            one.owner_uid = p.owner_uid;
            p = one;
        } else {
            self.ps.detach(loc);
            p.count = Some(1);
        }
        p.dir = Some(dir.into());
        self.ps.set_board(key, p);
        self.recompute();
    }

    fn move_to_hand(&mut self, loc: Location, p: Piece, idx: usize) -> MoveResult {
        let occ = self.ps.hand[idx].clone();
        if occ.as_ref().is_some_and(|q| q.uid == p.uid) {
            return Ok(());
        }
        let Area::Board(bi) = loc.area else {
            self.swap_containers(loc, p, idx);
            return Ok(());
        };
        let prep = self.state.is_prep();
        if p.kind == PieceKind::Token {
            let key = self.ps.board[bi].0.clone();
            self.ps.detach(loc);
            if let Err(p) = self.ps.return_token(
                p,
                occ.is_none().then_some(Location {
                    area: Area::Hand(idx),
                    item_index: None,
                }),
                false,
                prep,
            ) {
                self.ps.set_board(key, p);
                return Err(HAND_FULL);
            }
        } else {
            let own_stack = |q: &Piece| q.kind == PieceKind::Token && q.owner_uid == Some(p.uid);
            if occ.as_ref().is_none_or(own_stack) {
                self.ps.detach(loc);
                self.ps.remove_tokens_of(p.uid);
                self.ps.hand[idx] = Some(p);
            } else if let Some(mut q) = occ.filter(|q| q.kind == PieceKind::Chess) {
                let at = parse_key(&self.ps.board[bi].0).ok_or(BAD_TILE)?;
                if !self.legal(&q, at, None) {
                    return Err(BAD_TILE);
                }
                q.dir = Some(p.dir().into());
                self.ps.board[bi].1 = q.clone();
                let uid = p.uid;
                self.ps.hand[idx] = Some(p);
                self.ps.remove_tokens_of(uid);
                self.grant(&q);
            } else {
                let j = free_slot(&self.ps.hand)
                    .or_else(|| {
                        self.ps
                            .hand
                            .iter()
                            .position(|q| q.as_ref().is_some_and(own_stack))
                    })
                    .ok_or(HAND_FULL)?;
                self.ps.detach(loc);
                self.ps.remove_tokens_of(p.uid);
                self.ps.hand[j] = Some(p);
            }
        }
        self.recompute();
        Ok(())
    }

    fn swap_containers(&mut self, loc: Location, p: Piece, idx: usize) {
        let occ = self.ps.hand[idx].take();
        self.ps.detach(loc);
        self.ps.hand[idx] = Some(p);
        if let Some(q) = occ {
            match loc.area {
                Area::Hand(i) => self.ps.hand[i] = Some(q),
                Area::Temp(i) => self.ps.put_temp(i, q, self.state.is_prep()),
                _ => unreachable!(),
            }
        }
        self.recompute();
    }

    fn move_to_equipment(&mut self, loc: Location, p: Piece, idx: usize) -> MoveResult {
        let Area::Temp(src) = loc.area else {
            return Err(BAD_TARGET);
        };
        if src == idx {
            return Ok(());
        }
        let due = self.ps.temp_due(p.uid) as i32;
        let occ = self.ps.temp[idx].take();
        self.ps.detach(loc);
        let prep = self.state.is_prep();
        self.ps.put_temp(idx, p, prep);
        if let Some(q) = occ {
            let uid = q.uid;
            self.ps.put_temp(src, q, prep);
            if src >= TEMP_SIZE {
                self.ps.set_temp_due(uid, due);
            }
        }
        self.recompute();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shield_is_placed_on_an_adjacent_tile() {
        let gd = GameData::new(
            std::sync::Arc::new(json!({
                "chess":{"owner":{"rangeGrid":[[0,0],[0,1],[0,2]]}},
                "tokens":{"token_10032_jesca2_jckshd":{"ownerRange":false}}
            })),
            "mode_multi_normal",
        );
        let seat = serde_json::from_value(json!({"playerId":"p","seat":0})).unwrap();
        let ps = PlayerState::new(&gd, seat).unwrap();
        let owner: Piece = serde_json::from_value(json!({
            "uid":1,"kind":"chess","id":"owner","poolCopies":1,"boughtRound":1,"meta":{}
        }))
        .unwrap();
        let token: Piece = serde_json::from_value(json!({
            "uid":2,"kind":"token","id":"token_10032_jesca2_jckshd",
            "poolCopies":0,"boughtRound":1,"meta":{},"ownerUid":1
        }))
        .unwrap();
        for dir in ["RIGHT", "UP", "LEFT", "DOWN"] {
            let at = OwnerAt {
                tile: (10, 5),
                piece: &owner,
                dir,
            };
            let mut cells = ps.summon_range(&gd, &token, Some(&at)).unwrap();
            cells.sort_unstable();
            assert_eq!(cells, [(9, 5), (10, 4), (10, 6), (11, 5)]);
        }
    }

    #[test]
    fn reconstruct_uses_normal_range_in_prep_for_every_skill_and_facing() {
        // Mon3tr's normal range; her S3 changes it only during combat.
        let range: Vec<Tile> = (-1..=1)
            .flat_map(|r| (-1..=2).map(move |c| (r, c)))
            .collect();
        let combat: Vec<Tile> = (-1..=1)
            .flat_map(|r| (-1..=1).map(move |c| (r, c)))
            .collect();
        let rec = json!({"rangeGrid":range,"skills":[
            {"index":0}, {"index":1}, {"index":2,"rangeGrid":combat}
        ]});
        for skill in 0..3 {
            let grid = attack_range_grid(&rec, &json!({"skillIndex":skill}));
            assert_eq!(grid, range);
            for (dir, inside, outside) in [
                ("RIGHT", (10, 6), (10, 7)),
                ("UP", (11, 3), (12, 3)),
                ("LEFT", (8, 2), (8, 1)),
                ("DOWN", (7, 5), (6, 5)),
            ] {
                let tiles = board::owner_range_keys(&grid, (9, 4), dir);
                assert!(tiles.contains(&inside), "{skill} {dir}");
                assert!(!tiles.contains(&outside), "{skill} {dir}");
            }
        }
        // A melee piece can stand on the melee tile (10,6) but not on the ranged tile (10,5).
        let map = vec![((10, 6), Position::Melee), ((10, 5), Position::Ranged)];
        assert!(board::can_place(&map, Position::Melee, (10, 6)));
        assert!(!board::can_place(&map, Position::Melee, (10, 5)));
    }
}
