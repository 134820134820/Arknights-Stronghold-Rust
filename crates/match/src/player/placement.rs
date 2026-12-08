use super::{
    common::TEMP_SIZE,
    pieces::{Area, Location, Stow, grant_tokens_for},
};
use crate::{
    array,
    board::{self, DeployMap, Position, free_slot, parse_key, tile_key},
    flow::infra::EffectEvent,
    gamedata::GameData,
    int,
    match_state::{Match, MatchState},
    number,
    operator_traits::has_trait_for,
    player_state::{Piece, PieceKind, PlayerState},
    truthy,
};
use serde_json::{Value, json};
use simcore_model::grid::Tile;
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq)]
pub struct MoveError(pub &'static str, pub Option<&'static str>);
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

impl PlayerState {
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
        if !board::can_place(map, self.placement_of(gd, p), at) {
            return false;
        }
        if self.command_marks.iter().any(|m| {
            m["enemyId"] == "enemy_9038_achest"
                && m["row"] == at.0
                && m["col"] == at.1
                && (truthy(&m["persistent"]) || m["round"] == round)
        }) {
            return false;
        }
        self.summon_range(gd, p, owner)
            .is_none_or(|r| r.contains(&at))
            && self
                .summon_excluded(gd, p, owner)
                .is_none_or(|r| !r.contains(&at))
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

    pub(crate) fn room_for_out_of_range(
        &self,
        gd: &GameData,
        owner: &Piece,
        tile: Tile,
        dir: &str,
    ) -> bool {
        let at = OwnerAt {
            tile,
            piece: owner,
            dir,
        };
        let stacks: BTreeSet<_> = self
            .hand
            .iter()
            .chain(&self.temp)
            .flatten()
            .filter(|p| p.kind == PieceKind::Token && p.owner_uid == Some(owner.uid))
            .map(|p| p.id.as_str())
            .collect();
        let need: BTreeSet<_> = self
            .board
            .iter()
            .filter(|(k, p)| {
                p.kind == PieceKind::Token
                    && p.owner_uid == Some(owner.uid)
                    && !stacks.contains(p.id.as_str())
                    && parse_key(k).is_some_and(|t| {
                        self.summon_range(gd, p, Some(&at))
                            .is_some_and(|r| !r.contains(&t))
                            || self
                                .summon_excluded(gd, p, Some(&at))
                                .is_some_and(|r| r.contains(&t))
                    })
            })
            .map(|(_, p)| p.id.as_str())
            .collect();
        let free = board::count_free(&self.hand)
            + if self.equip_hand(gd) {
                0
            } else {
                board::count_free(&self.temp)
            };
        need.len() <= free
    }

    pub(crate) fn return_token(
        &mut self,
        gd: &GameData,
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
            gd,
            p,
            prep,
            Stow {
                allow_temp,
                prefer_idx,
                ..Stow::default()
            },
        )
        .map(|_| ())
    }

    fn put_back(&mut self, gd: &GameData, loc: Location, piece: Piece, prep: bool) {
        if !self.equip_hand(gd)
            && let Area::Temp(i) = loc.area
            && self.temp[i].is_none()
        {
            self.put_temp(gd, i, piece, prep);
        } else {
            let _ = self.stow(
                gd,
                piece,
                prep,
                Stow {
                    prefer_idx: hand_index(Some(loc.area)),
                    ..Stow::default()
                },
            );
        }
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
                let _ = self.return_token(gd, p, None, true, prep);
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
    pub(crate) fn board_move_check(
        &self,
        seat: usize,
        map: &DeployMap,
        loc: Location,
        p: &Piece,
        tile: Tile,
    ) -> MoveResult {
        let ps = &self.players[seat];
        let key = tile_key(tile);
        let occ = ps.board.iter().find(|(k, _)| *k == key).map(|(_, q)| q);
        let source = match loc.area {
            Area::Board(i) => parse_key(&ps.board[i].0),
            _ => None,
        };
        let owner_after =
            source
                .zip(occ.filter(|q| Some(q.uid) == p.owner_uid))
                .map(|(tile, piece)| OwnerAt {
                    tile,
                    piece,
                    dir: piece.dir(),
                });
        if !ps.legal(
            &self.gd,
            map,
            self.state.round,
            p,
            tile,
            owner_after.as_ref(),
        ) {
            return Err(BAD_TILE);
        }
        if occ.is_some_and(|q| q.uid == p.uid) {
            return Ok(());
        }
        if let Area::Board(_) = loc.area {
            if let Some(q) = occ {
                let own = p.kind == PieceKind::Chess
                    && q.kind == PieceKind::Token
                    && q.owner_uid == Some(p.uid);
                if !own
                    && !ps.legal(
                        &self.gd,
                        map,
                        self.state.round,
                        q,
                        source.ok_or(BAD_TILE)?,
                        None,
                    )
                {
                    return Err(BAD_TILE);
                }
            }
        } else if p.kind == PieceKind::Token {
            if occ.is_some() {
                return Err(MoveError("BAD_TILE", Some("occupied")));
            }
            if !ps.board.iter().any(|(_, h)| Some(h.uid) == p.owner_uid) {
                return Err(MoveError("BAD_TARGET", Some("owner not deployed")));
            }
        } else if !occ.is_some_and(|q| q.kind == PieceKind::Chess)
            && ps.deploy_count() >= ps.deploy_cap(&self.gd)
        {
            return Err(MoveError("BOARD_FULL", None));
        }
        Ok(())
    }
    pub(crate) fn hand_move_check(
        &self,
        seat: usize,
        map: &DeployMap,
        loc: Location,
        p: &Piece,
        idx: usize,
    ) -> MoveResult {
        let ps = &self.players[seat];
        if p.kind == PieceKind::Item && ps.equip_hand(&self.gd) {
            return Err(BAD_TILE);
        }
        let occ = ps.hand.get(idx).ok_or(BAD_TARGET)?.as_ref();
        let Area::Board(i) = loc.area else {
            return Ok(());
        };
        if p.kind == PieceKind::Token {
            let stack =
                ps.hand.iter().chain(&ps.temp).flatten().any(|q| {
                    q.kind == PieceKind::Token && q.owner_uid == p.owner_uid && q.id == p.id
                });
            return if stack || free_slot(&ps.hand).is_some() {
                Ok(())
            } else {
                Err(HAND_FULL)
            };
        }
        if let Some(q) = occ.filter(|q| q.kind == PieceKind::Chess) {
            let at = parse_key(&ps.board[i].0).ok_or(BAD_TILE)?;
            return if ps.legal(&self.gd, map, self.state.round, q, at, None) {
                Ok(())
            } else {
                Err(BAD_TILE)
            };
        }
        if free_slot(&ps.hand).is_some()
            || ps
                .hand
                .iter()
                .flatten()
                .any(|q| q.kind == PieceKind::Token && q.owner_uid == Some(p.uid))
        {
            Ok(())
        } else {
            Err(HAND_FULL)
        }
    }

    pub fn move_piece(
        &mut self,
        seat: usize,
        uid: u64,
        to: &Value,
        dir: Option<&Value>,
    ) -> MoveResult {
        self.apply_move_piece(seat, uid, to, dir)
    }

    fn apply_move_piece(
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
        if to["area"] == "board" {
            if p.kind == PieceKind::Item {
                return Err(BAD_TARGET);
            }
            let tile = int(&to["row"])
                .zip(int(&to["col"]))
                .filter(|&at| board::in_field(at))
                .ok_or(BAD_TILE)?;
            self.board_move_check(seat, &map, loc, &p, tile)?;
        }
        if to["area"] == "hand" {
            self.hand_move_check(
                seat,
                &map,
                loc,
                &p,
                index(&to["idx"], ps.hand.len()).ok_or(BAD_TARGET)?,
            )?;
        }
        let start = self.effect_events.len();
        let mut mv = Placement {
            gd: &self.gd,
            state: &mut self.state,
            ps: &mut self.players[seat],
            events: &mut self.effect_events,
        };
        let result = match to["area"].as_str() {
            Some("board") => {
                if p.kind == PieceKind::Item {
                    return Err(MoveError(
                        "BAD_TARGET",
                        Some("items are equipped, not placed"),
                    ));
                }
                let direction = dir.or_else(|| to.get("dir"));
                let dir = board::parse_dir(direction.unwrap_or(&Value::Null))
                    .ok_or(MoveError("BAD_TARGET", Some("bad dir")))?;
                let tile = int(&to["row"])
                    .zip(int(&to["col"]))
                    .filter(|&at| board::in_field(at))
                    .ok_or(BAD_TILE)?;
                if p.kind == PieceKind::Token {
                    mv.move_token_to_board(loc, p, tile, dir)
                } else {
                    mv.move_chess_to_board(loc, p, tile, dir)
                }
            }
            Some("hand") => {
                if mv.ps.equip_hand(mv.gd) && p.kind == PieceKind::Item {
                    return Err(BAD_TILE);
                }
                let idx = index(&to["idx"], mv.ps.hand.len()).ok_or(BAD_TARGET)?;
                mv.move_to_hand(loc, p, idx)
            }
            Some("temp") if mv.ps.equip_hand(mv.gd) => {
                if p.kind != PieceKind::Item {
                    return Err(BAD_TILE);
                }
                let idx = index(&to["idx"], TEMP_SIZE).ok_or(BAD_TARGET)?;
                mv.move_to_equipment(loc, p, idx)
            }
            _ => Err(BAD_TARGET),
        };
        result?;
        self.sync_command(seat);
        self.run_queued_effects(start);
        Ok(())
    }
}

fn index(v: &Value, size: usize) -> Option<usize> {
    usize::try_from(int(v)?).ok().filter(|&i| i < size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shield_uses_ability_adjacency_instead_of_owners_attack_range() {
        let gd = GameData::new(
            std::sync::Arc::new(json!({
                "chess":{"owner":{"rangeGrid":[[0,0],[0,1],[0,2]]}},
                "tokens":{"token_10032_jesca2_jckshd":{"ownerRange":false}}
            })),
            "mode_multi_normal",
        );
        let seat = serde_json::from_value(json!({"playerId":"p","seat":0,"isBot":true})).unwrap();
        let ps = PlayerState::new(&gd, seat, &Value::Null, None).unwrap();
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
        // S3 range changes only during combat; prep placement always uses base range.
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
        // Melee tile (10, 6) accepts melee placement while ranged tile (10, 5) does not.
        let map = vec![((10, 6), Position::Melee), ((10, 5), Position::Ranged)];
        assert!(board::can_place(&map, Position::Melee, (10, 6)));
        assert!(!board::can_place(&map, Position::Melee, (10, 5)));
    }
}

struct Placement<'a> {
    gd: &'a GameData,
    state: &'a mut MatchState,
    ps: &'a mut PlayerState,
    events: &'a mut Vec<EffectEvent>,
}
impl Placement<'_> {
    fn at(&self, key: &str) -> Option<Piece> {
        self.ps
            .board
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, p)| p.clone())
    }
    fn recompute(&mut self) {
        self.ps.recompute(self.gd, self.state, self.events);
    }
    fn grant(&mut self, p: &Piece) {
        grant_tokens_for(self.gd, self.state, self.ps, p);
    }

    fn reorient(&mut self, loc: Location, p: &Piece, at: Tile, dir: &str) -> MoveResult {
        if p.dir() == dir {
            return Ok(());
        }
        if p.kind == PieceKind::Chess && !self.ps.room_for_out_of_range(self.gd, p, at, dir) {
            return Err(HAND_FULL);
        }
        self.ps.piece_at_mut(loc).unwrap().dir = Some(dir.into());
        self.recompute();
        Ok(())
    }

    fn move_chess_to_board(
        &mut self,
        loc: Location,
        mut p: Piece,
        at: Tile,
        dir: &str,
    ) -> MoveResult {
        let key = tile_key(at);
        let occ = self.at(&key);
        if occ.as_ref().is_some_and(|q| q.uid == p.uid) {
            return self.reorient(loc, &p, at, dir);
        }
        let prep = self.state.is_prep();
        p.dir = Some(dir.into());
        if let Area::Board(i) = loc.area {
            if let Some(q) = occ {
                self.ps.board[i].1 = q.clone();
                if q.kind == PieceKind::Chess {
                    self.ps.lift_tokens_of(self.gd, q.uid, None, prep);
                }
            } else {
                self.ps.detach(loc);
            }
            let uid = p.uid;
            self.ps.set_board(key, p);
            self.ps.lift_tokens_of(self.gd, uid, None, prep);
            self.recompute();
            return Ok(());
        }
        self.ps.detach(loc);
        if let Some(q) = occ {
            let at = self.ps.find(q.uid).unwrap();
            self.ps.detach(at);
            if q.kind == PieceKind::Chess {
                self.ps.remove_tokens_of(q.uid);
                self.ps.put_back(self.gd, loc, q, prep);
            } else {
                let _ = self.ps.return_token(self.gd, q, Some(loc), true, prep);
            }
        }
        self.ps.set_board(key, p.clone());
        self.grant(&p);
        self.recompute();
        if self
            .ps
            .chess(self.gd, &p.id)
            .and_then(|r| r["charId"].as_str())
            .is_some_and(|id| has_trait_for(self.gd, id))
        {
            self.events.push(EffectEvent {
                player_id: self.ps.player_id.clone(),
                hook: "onTraitDeploy",
                piece: Some(p),
                holder_uid: None,
                data: json!({}),
            });
        }
        Ok(())
    }

    fn move_token_to_board(
        &mut self,
        loc: Location,
        mut p: Piece,
        at: Tile,
        dir: &str,
    ) -> MoveResult {
        let key = tile_key(at);
        let occ = self.at(&key);
        if occ.as_ref().is_some_and(|q| q.uid == p.uid) {
            return self.reorient(loc, &p, at, dir);
        }
        let uid = p.uid;
        p.dir = Some(dir.into());
        if let Area::Board(i) = loc.area {
            if let Some(q) = &occ {
                self.ps.board[i].1 = q.clone();
            } else {
                self.ps.detach(loc);
            }
            self.ps.set_board(key, p);
            if let Some(q) = occ.filter(|q| q.kind == PieceKind::Chess) {
                self.ps
                    .lift_tokens_of(self.gd, q.uid, Some(uid), self.state.is_prep());
            }
        } else {
            if p.count() > 1 {
                self.ps.piece_at_mut(loc).unwrap().count = Some(p.count() - 1);
                let mut one = self.state.new_piece(PieceKind::Token, p.id);
                one.owner_uid = p.owner_uid;
                one.dir = p.dir;
                p = one;
            } else {
                self.ps.detach(loc);
                p.count = Some(1);
            }
            self.ps.set_board(key, p);
        }
        self.recompute();
        Ok(())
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
                self.gd,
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
                Area::Temp(i) => self.ps.put_temp(self.gd, i, q, self.state.is_prep()),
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
        let due = self.ps.temp_due(self.gd, p.uid) as i32;
        let occ = self.ps.temp[idx].take();
        self.ps.detach(loc);
        let prep = self.state.is_prep();
        self.ps.put_temp(self.gd, idx, p, prep);
        if let Some(q) = occ {
            let uid = q.uid;
            self.ps.put_temp(self.gd, src, q, prep);
            if src >= TEMP_SIZE {
                self.ps.set_temp_due(uid, due);
            }
        }
        self.recompute();
        Ok(())
    }
}
