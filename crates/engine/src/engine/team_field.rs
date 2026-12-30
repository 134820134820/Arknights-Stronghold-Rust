use super::deployment_poll::{DeployTerms, board_dir};
use super::*;
use std::collections::BTreeMap;

// The deployable board, and the row offset of the boss field.
const BOARD_ROWS: (i32, i32) = (9, 12);
const BOARD_COLS: (i32, i32) = (2, 10);
const BOSS_ROW_OFFSET: i32 = -7;
/// 调和, whose members pass for any core bond.
const HARMONY: &str = "maniShip";

/// The bonds a hand chess may hold to take over from this operator when it leaves.
#[derive(Debug, Default)]
struct BenchSwitch(Option<Vec<String>>);

#[derive(Debug, Default)]
struct RebornBarred(bool);

// Players in this battle, in input order.
#[derive(Debug)]
pub(super) struct TeamField {
    pub players: Vec<FieldPlayer>,
    /// A leader or hidden field of a co-op mode, whether one or both of its seats fight.
    multi_final: bool,
    /// Both leaders of a two-leader level come: on every seat's field while the first leader group has two seats.
    pub second_leader: bool,
}

#[derive(Debug)]
pub(super) struct FieldPlayer {
    pub id: String,
    arena_row_offset: i32,
    pub(super) roster_start: usize,
    pub(super) roster_end: usize,
    pub(super) effects: Option<PlayerEffects>,
    /// The hand's chess pieces, by slot.
    bench: BTreeMap<u64, BenchPiece>,
    /// The pieces of the hand that have a deck talent, and every deck talent of the squad with its holder on the board.
    bench_holders: Vec<UnitContent>,
    deck: Vec<(Talent, Option<usize>)>,
    /// The player's input, kept for characters that land after the opening roster.
    pub(super) landing_player: Option<Rc<Value>>,
    pub(super) dp: f64,
    pub(super) dp_floor: f64,
    pub(super) settlement: FieldSettlement,
    mirror: bool,
    absolute: bool,
    col_offset: i32,
    row_offset: Option<i32>,
    final_field: bool,
}

#[derive(Clone, Debug)]
enum BenchPiece {
    /// Not fielded in this battle yet.
    Fresh(Rc<BenchChess>),
    /// The operator that was switched out into this slot; its card's redeploy timer runs on here.
    Switched(usize),
}

#[derive(Debug)]
struct BenchChess {
    input: Value,
    loadout: Arc<UnitRow>,
    ranged: bool,
    melee: bool,
}

impl FieldPlayer {
    pub(super) fn effects<'a>(&'a self, fallback: &'a PlayerEffects) -> &'a PlayerEffects {
        self.effects.as_ref().unwrap_or(fallback)
    }

    pub(super) fn load_bench(
        &mut self,
        player: &Value,
        rows: &[Arc<UnitRow>],
        effects: &Value,
        load: LoadUnit,
    ) -> SimResult<()> {
        let inputs = list(&player["bench"]);
        if inputs.len() != rows.len() {
            return Err(format!("missing bench loadouts for {}", self.id));
        }
        self.landing_player = (!inputs.is_empty()).then(|| Rc::new(player.clone()));
        self.bench = inputs
            .iter()
            .zip(rows)
            .map(|(input, row)| {
                let ranged = effects["units"][input["chessId"].as_str().unwrap_or_default()]
                    ["position"]
                    == "RANGED"
                    || row.position.as_deref() == Some("RANGED");
                let slot = input["idx"].as_u64().ok_or("bench[].idx")?;
                let chess = BenchChess {
                    melee: !ranged,
                    ranged: ranged || row.place_on_ranged,
                    input: input.clone(),
                    loadout: row.clone(),
                };
                Ok((slot, BenchPiece::Fresh(Rc::new(chess))))
            })
            .collect::<SimResult<_>>()?;
        self.bench_holders = rows
            .iter()
            .filter(|row| row.definition["charId"].as_str().is_some_and(|id| DECK_TALENTS.contains(&id)))
            .map(|row| unit_content(load, row, "full"))
            .collect::<SimResult<_>>()?;
        Ok(())
    }
}

impl TeamField {
    /// Count the board and hand together at battle start. The count lasts through the battle.
    /// Seats sharing a field share deck talents. Each uses its own deck count.
    pub(super) fn settle_decks(&mut self, roster: &mut [Actor]) {
        let squads: Vec<Vec<(Rc<UnitContent>, Option<usize>)>> = self
            .players
            .iter_mut()
            .map(|player| {
                (player.roster_start..player.roster_end)
                    .filter(|&i| roster[i].token.is_none())
                    .filter_map(|i| Some((roster[i].op.clone()?, Some(i))))
                    .chain(std::mem::take(&mut player.bench_holders).into_iter().map(|content| (Rc::new(content), None)))
                    .collect()
            })
            .collect();
        for (player, squad) in self.players.iter_mut().zip(&squads) {
            for (content, holder) in squads.iter().flatten() {
                for talent in &content.talents {
                    let works = match talent {
                        Talent::RosterPermanent { covers, at_least, .. } => {
                            *at_least == 0 || squad.iter().filter(|(c, _)| c.is_covered(*covers)).count() >= *at_least
                        }
                        Talent::RosterValue { .. } | Talent::DeckCostFloor(_) => true,
                        _ => false,
                    };
                    if works {
                        player.deck.push((talent.clone(), *holder));
                    }
                }
            }
            player.dp_floor = player
                .deck
                .iter()
                .filter_map(|(talent, _)| if let Talent::DeckCostFloor(cost) = talent { Some(*cost) } else { None })
                .max_by(f64::total_cmp)
                .unwrap_or(0.);
            for &(_, unit) in squad {
                for (talent, holder) in &player.deck {
                    if let Some(unit) = unit {
                        roster[unit].put_roster_talent(talent, *holder);
                    }
                }
            }
        }
    }

    pub(super) fn has_bench(&self) -> bool {
        self.players.iter().any(|player| !player.bench.is_empty())
    }

    /// The input validator owns the allowed player ids, coordinate modes, and offsets.
    pub(super) fn from_input(spec: &BattleInput) -> SimResult<Self> {
        let final_field = spec.kind.is_final();
        let players = spec
            .players
            .iter()
            .map(|player| {
                Ok(FieldPlayer {
                    id: player["playerId"].as_str().ok_or("playerId")?.into(),
                    // The ten regulation stages share the same 36x55 arena.
                    // The offset maps field rows to arena rows.
                    arena_row_offset: match spec.kind {
                        BattleKind::Boss | BattleKind::Hidden => 15,
                        BattleKind::Unite => 0,
                        BattleKind::Normal => match player["seat"].as_u64() {
                            Some(2 | 3) => 29 - 7,
                            _ => -7,
                        },
                    },
                    roster_start: 0,
                    roster_end: 0,
                    effects: None,
                    bench: BTreeMap::new(),
                    bench_holders: Vec::new(),
                    deck: Vec::new(),
                    landing_player: None,
                    dp: spec.dp_init,
                    dp_floor: 0.,
                    settlement: FieldSettlement::default(),
                    mirror: final_field && player["side"] == "R",
                    absolute: player["coords"] == "field",
                    col_offset: num(player, "colOffset", 0.) as i32,
                    row_offset: player["rowOffset"].as_f64().map(|n| n as i32),
                    final_field,
                })
            })
            .collect::<SimResult<_>>()?;
        let multi_final = final_field
            && spec
                .mode
                .as_str()
                .is_some_and(|id| id.starts_with("mode_multi_"));
        Ok(Self {
            players,
            multi_final,
            second_leader: multi_final && spec.first_group >= 2,
        })
    }

    /// An unassigned tile belongs to the player on its half of the field.
    pub(super) fn owner_for_column(&self, column: Option<f64>) -> Option<usize> {
        let first = self.players.first().map(|_| 0);
        if self.players.len() < 2 {
            return first;
        }
        column
            .and_then(|col| {
                self.players
                    .iter()
                    .position(|p| (p.mirror || p.col_offset >= 8) == (col >= 11.))
            })
            .or(first)
    }

    /// A paired final shares one deployment list across both players. Otherwise each player has a list,
    /// including that player's tokens, in input order.
    pub(super) fn initial_deployment_order(&self, roster: &[Actor], bottom_up: bool) -> Vec<usize> {
        let paired_final = self.players.len() == 2 && self.players[0].final_field;
        let mut order = Vec::with_capacity(roster.len());
        for (index, actor) in roster.iter().enumerate() {
            let Some(slot) = actor.field_owner else {
                continue;
            };
            if actor.defer_deploy || actor.op.is_none() {
                continue;
            }
            let (row, col) = actor.tile();
            let (group, distance, x, y) = if paired_final {
                // map_unit already mirrored the right seat. Both 21-column arenas
                // have the same local midpoint. Equal distances use the lower column.
                (0, col.abs_diff(targeting::COLS / 2), col, -row)
            } else {
                let col = if self.players[slot].mirror { -col } else { col };
                let (x, y) = if bottom_up { (row, col) } else { (col, -row) };
                (slot, 0, x, y)
            };
            order.push((
                group,
                actor.token.is_some(),
                std::cmp::Reverse(distance),
                x,
                y,
                index,
            ));
        }
        order.sort_unstable();
        order.into_iter().map(|key| key.5).collect()
    }
}

impl FieldPlayer {
    pub(super) fn boss_deployment_boundary(&self, col: i32) -> Option<i32> {
        self.final_field.then(|| {
            if col > BOARD_COLS.1 {
                targeting::COLS - 1 - BOARD_COLS.1
            } else {
                BOARD_COLS.1
            }
        })
    }

    fn board_tile(&self, (row, col): Tile) -> Tile {
        let row = row.saturating_add(self.row_offset.unwrap_or(if self.final_field && row >= 7 {
            BOSS_ROW_OFFSET
        } else {
            0
        }));
        let col = if self.mirror {
            if col <= 10 {
                (targeting::COLS - 1).saturating_sub(col)
            } else {
                col
            }
        } else {
            col.saturating_add(self.col_offset)
        };
        (row, col)
    }

    // Board bounds are mapped to this player's field even when the roster already uses field coordinates.
    pub(super) fn on_board(&self, (r, c): Tile) -> bool {
        let (r0, c0) = self.board_tile((BOARD_ROWS.0, BOARD_COLS.0));
        let (r1, c1) = self.board_tile((BOARD_ROWS.1, BOARD_COLS.1));
        (r0..=r1).contains(&r) && (c0.min(c1)..=c0.max(c1)).contains(&c)
    }

    // Absolute coordinates leave both the tile and the direction unchanged.
    pub(super) fn map_unit<'a>(&self, tile: Tile, dir: &'a str, absolute: bool) -> (Tile, &'a str) {
        if absolute || self.absolute {
            return (tile, dir);
        }
        let dir = match (self.mirror, dir) {
            (true, "LEFT") => "RIGHT",
            (true, "RIGHT") => "LEFT",
            _ => dir,
        };
        (self.board_tile(tile), dir)
    }
}

impl Battle {
    /// Once `unit` has left the field, the rightmost hand chess holding one of `bonds` takes its tile. Every
    /// rule that calls the hand in marks the operator here; several marks on one operator widen the accepted
    /// bonds and still bring a single chess.
    pub fn mark_bench_switch(&mut self, unit: usize, bonds: &[String]) {
        let mark = self.actors[unit]
            .fields
            .content
            .get_or_default::<BenchSwitch>();
        match &mut mark.0 {
            Some(held) if held.is_empty() || bonds.is_empty() => held.clear(),
            Some(held) => {
                for bond in bonds {
                    if !held.contains(bond) {
                        held.push(bond.clone());
                    }
                }
            }
            none => *none = Some(bonds.to_vec()),
        }
    }

    /// A hand chess could take over from `unit` right now.
    pub fn has_bench_switch(&self, unit: usize, bonds: &[String]) -> bool {
        self.bench_candidate(unit, bonds).is_some()
    }

    pub fn hand_over(&mut self, unit: usize) {
        if !self.actors[unit].alive || !self.has_bench_switch(unit, &[]) {
            return;
        }
        self.mark_bench_switch(unit, &[]);
        self.actors[unit].fields.content.get_or_default::<RebornBarred>().0 = true;
        self.knock_out(unit);
        self.actors[unit].fields.content.get_or_default::<RebornBarred>().0 = false;
    }

    pub fn reborn_barred(&self, unit: usize) -> bool {
        self.actors[unit].content.get::<RebornBarred>().is_some_and(|barred| barred.0)
    }

    /// Check replacements from the right end of the hand.
    fn bench_candidate(&self, unit: usize, bonds: &[String]) -> Option<u64> {
        let seat = self.actors.get(unit)?.field_owner?;
        let tile = self.actors[unit].home_tile();
        if !self.grid.inside(tile) || self.reserved(tile, Some(unit)) {
            return None;
        }
        // With 调和 active, its members count as members of every core bond.
        let harmony = self.field_effects(seat).layers.is_active(HARMONY)
            && self.landing_data.as_ref().is_some_and(|data| {
                bonds
                    .iter()
                    .any(|id| data["synergies"][id]["core"] == true)
            });
        let accepts =
            |held: &str| harmony && held == HARMONY || bonds.iter().any(|bond| bond == held);
        let any = bonds.is_empty();
        self.field.players[seat]
            .bench
            .iter()
            .rev()
            .find(|(_, piece)| match piece {
                BenchPiece::Fresh(chess) => {
                    (any || list(&chess.input["bonds"]).iter().filter_map(Value::as_str).any(accepts))
                        && (chess.ranged && self.grid.can_stand_ranged(tile)
                            || chess.melee && self.grid.can_stand(tile))
                }
                BenchPiece::Switched(i) => {
                    let actor = &self.actors[*i];
                    // The card has to be ready again.
                    actor.respawn <= self.time() + 1e-9
                        && (any || actor.bonds.iter().any(|held| accepts(held)))
                        && self.tile_suits(*i, tile)
                }
            })
            .map(|(&slot, _)| slot)
    }

    /// The uids of the chess pieces in a player's hand right now.
    pub fn bench_uids(&self, seat: usize) -> Vec<Value> {
        self.field.players[seat]
            .bench
            .values()
            .map(|piece| match piece {
                BenchPiece::Fresh(chess) => chess.input["uid"].clone(),
                BenchPiece::Switched(i) => self.actors[*i].uid.clone(),
            })
            .collect()
    }

    pub fn seat_count(&self) -> usize {
        self.field.players.len()
    }

    /// The definitions of the chess pieces in a player's hand that have not been fielded in this battle.
    pub fn hand_definitions(&self, seat: usize) -> impl Iterator<Item = &Value> {
        self.field.players[seat].bench.values().filter_map(|piece| match piece {
            BenchPiece::Fresh(chess) => Some(&*chess.loadout.definition),
            BenchPiece::Switched(_) => None,
        })
    }

    /// A revival card reserves the tile. Otherwise the replacement inherits the position and facing.
    pub(super) fn switch_with_bench(&mut self, unit: usize) {
        let actor = &self.actors[unit];
        if !actor.is_waiting_operator() || actor.has_reborn_card() {
            return;
        }
        let Some(bonds) = self.actors[unit]
            .fields
            .content
            .get_mut::<BenchSwitch>()
            .and_then(|mark| mark.0.take())
        else {
            return;
        };
        let Some(slot) = self.bench_candidate(unit, &bonds) else {
            return;
        };
        if let Some(arrived) = self.replace_with_bench_piece(unit, slot) {
            self.on_bench_switch(unit, arrived);
        }
    }

    /// The two chess pieces trade places. The bench piece deploys on the tile and with the facing of the
    /// operator it replaces, whose card takes the freed hand slot.
    fn replace_with_bench_piece(&mut self, replaced: usize, slot: u64) -> Option<usize> {
        let seat = self.field_slot(replaced);
        let tile = self.actors[replaced].home_tile();
        let dir = board_dir(&self.actors[replaced]);
        let piece = self.field.players[seat]
            .bench
            .insert(slot, BenchPiece::Switched(replaced))?;
        self.actors[replaced].benched = true;
        let arrived = match &piece {
            BenchPiece::Fresh(chess) => self.field_bench_chess(seat, tile, dir, chess),
            BenchPiece::Switched(i) => self.return_from_bench(*i, tile, dir).then_some(*i),
        };
        if let Some(i) = arrived {
            self.replace_board_piece(replaced, i);
        } else {
            self.actors[replaced].benched = false;
            self.field.players[seat].bench.insert(slot, piece);
        }
        arrived
    }

    fn field_bench_chess(
        &mut self,
        seat: usize,
        tile: Tile,
        dir: &str,
        chess: &BenchChess,
    ) -> Option<usize> {
        let mut actor = self.prepare_hand_actor(seat, tile, dir, &chess.loadout, &chess.input)?;
        actor.apply_equipment_bonds(&chess.input, self.landing_data.as_ref()?);
        self.deploy_hand_actor(actor, &chess.input)
    }

    /// A switched-out card comes back as an ordinary free redeployment on its new tile.
    fn return_from_bench(&mut self, i: usize, tile: Tile, dir: &'static str) -> bool {
        let home = std::mem::replace(&mut self.actors[i].home, tile);
        self.actors[i].benched = false;
        let terms = DeployTerms {
            dir: Some(dir),
            ..DeployTerms::default()
        };
        if !self.deploy_at(i, false, Some(tile), None, terms) {
            self.actors[i].home = home;
            self.actors[i].benched = true;
            return false;
        }
        true
    }

    fn prepare_hand_actor(
        &mut self,
        seat: usize,
        tile: Tile,
        dir: &str,
        row: &Arc<UnitRow>,
        input: &Value,
    ) -> Option<Actor> {
        let content = match unit_content(self.registry.unit, row, "full") {
            Ok(content) => content,
            Err(reason) => {
                self.fault.get_or_insert(reason);
                return None;
            }
        };
        let mut actor = Actor::from_unit(Rc::new(content), tile, row.name.clone(), &self.buff_seq);
        actor.fields.dir = dir.into();
        actor.uid = input["uid"].clone();
        actor.field_owner = Some(seat);
        actor
            .fields
            .bonds
            .extend(row.bonds.iter().flatten().cloned());
        if let Some(init) = actor.op.as_ref().and_then(|c| c.init_actor_state) {
            init(&mut actor.fields.content);
        }
        if let Err(reason) = token_content::attach(
            std::slice::from_mut(&mut actor),
            &[],
            std::slice::from_ref(row),
        ) {
            self.fault.get_or_insert(reason);
            return None;
        }
        Some(actor)
    }

    /// The greatest `Talent::RosterValue` of that key in the deck of operator `i`, if it covers it.
    pub fn roster_value(&self, i: usize, wanted: &str) -> Option<f64> {
        let actor = &self.actors[i];
        let content = actor.op.as_deref().filter(|_| actor.is_operator())?;
        let seat = self.field.players.get(actor.field_owner?)?;
        seat.deck
            .iter()
            .filter_map(|(talent, _)| match talent {
                Talent::RosterValue { key, value, covers } if *key == wanted && content.is_covered(*covers) => Some(*value),
                _ => None,
            })
            .max_by(f64::total_cmp)
    }

    fn deploy_hand_actor(&mut self, actor: Actor, input: &Value) -> Option<usize> {
        let unit = self.actors.len();
        let ground = actor
            .op
            .as_ref()
            .is_some_and(|op| op.deployment_position == Some(DeploymentPosition::Melee));
        self.push_actor(actor);
        let seat = self.field_slot(unit);
        for (talent, holder) in &self.field.players[seat].deck {
            self.actors[unit].put_roster_talent(talent, *holder);
        }
        self.install_talent_auras(unit);
        self.install_unit(unit);
        self.install_actor_hooks(unit);
        if !self.land(unit, input) {
            self.actors[unit].removed = true;
            self.remove_actor_handlers(unit);
            return None;
        }
        if !self.deploy(unit, false) {
            self.actors[unit].removed = true;
            self.remove_actor_handlers(unit);
            return None;
        }
        if ground {
            let seat = self.field_slot(unit);
            let local = unit - self.field.players[seat].roster_start;
            let effects = self.field_effects_mut(seat);
            for revive in effects.hooks_mut::<ReviveOnExit>() {
                revive.add_ground_operator(local);
            }
        }
        Some(unit)
    }

    /// Whether bench arrivals can introduce new seat effects after setup.
    pub fn can_install_late_garrisons(&self) -> bool {
        self.field.has_bench() && self.registry.land.is_some()
    }

    /// Give a character that lands after the opening roster every effect that covers it: run the content installer after
    /// the kit is installed and before the first deployment.
    pub(super) fn land(&mut self, unit: usize, input: &Value) -> bool {
        let seat = self.field_slot(unit);
        let (Some(install), Some(player), Some(data)) = (
            self.registry.land,
            self.field.players[seat].landing_player.clone(),
            self.landing_data.clone(),
        ) else {
            return true;
        };
        let effects = self.field_effects(seat);
        let layer_gains = effects.layers.gains_enabled();
        match install(self, unit, &player, input, &data, layer_gains) {
            Ok(()) => true,
            Err(reason) => {
                self.fault.get_or_insert(reason);
                false
            }
        }
    }

    /// Translate the local combat row to the regulation arena's grid row.
    pub fn arena_row(&self, slot: usize, row: i32) -> i32 {
        row + self.field.players[slot].arena_row_offset
    }

    /// Whether placement in the owner's field mirrors column offsets.
    pub fn field_mirrored(&self, owner: usize) -> bool {
        self.actors[owner]
            .field_owner
            .and_then(|seat| self.field.players.get(seat))
            .is_some_and(|field| field.mirror)
    }

    /// Resolve a command position with the same field and mirror rules as a deployed unit.
    pub fn map_player_tile(&self, player: &str, tile: Tile) -> Option<Tile> {
        let player = self.field.players.iter().find(|field| field.id == player)?;
        Some(player.map_unit(tile, "RIGHT", false).0)
    }

    /// Credit one player's coin balance.
    pub fn add_field_coins(&mut self, player: &str, amount: f64) -> f64 {
        let Some(slot) = self
            .field
            .players
            .iter()
            .position(|field| field.id == player)
        else {
            return 0.;
        };
        if !(amount.is_finite() && amount > 0.) {
            return 0.;
        }
        self.coins += amount;
        if self.field.players.len() > 1 {
            self.field.players[slot].settlement.coins += amount;
        }
        amount
    }

    pub fn on_own_board(&self, owner: usize, tile: Tile) -> bool {
        self.actors[owner]
            .field_owner
            .and_then(|slot| self.field.players.get(slot))
            .is_some_and(|player| player.on_board(tile))
    }

    /// Whether the tile is on any player's board, optionally with the empty half of a multiplayer final
    /// field.
    pub fn on_field_board(&self, tile: Tile, include_empty_final_half: bool) -> bool {
        let (row, col) = tile;
        self.field.players.iter().any(|p| p.on_board(tile))
            || (include_empty_final_half
                && self.field.multi_final
                && (BOARD_ROWS.0 + BOSS_ROW_OFFSET..=BOARD_ROWS.1 + BOSS_ROW_OFFSET).contains(&row)
                && (BOARD_COLS.0..targeting::COLS - BOARD_COLS.0).contains(&col))
    }

    // Restore carried HP and SP after the opening effects have established the stats.
    pub(super) fn restore_carried_units(&mut self) {
        let now = self.time();
        for i in 0..self.n_ops {
            let actor = &mut self.actors[i];
            let Some(unit) = actor.op.clone() else {
                continue;
            };
            if actor.carry.down {
                if !actor.alive && !actor.removed && actor.seq > 0 {
                    // Preserve the elapsed fraction of the redeployment timer.
                    let left = 1. - actor.carry.respawn_progress.unwrap_or(0.).clamp(0., 1.);
                    actor.respawn = now
                        + (unit.stats.respawn_time * actor.mul(Attr::RedeployMul)).max(0.) * left;
                }
                continue;
            }
            if !actor.alive {
                continue;
            }
            if actor.token.is_none()
                && let Some(ratio) = actor.carry.hp_pct.filter(|r| *r > 0.)
            {
                actor.set_current_hp(actor.s.hp * ratio.min(1.));
            }
            if let Some(total) = actor.carry.sp
                && let Some(skill) = &unit.skill
            {
                self.set_total_skill_points(i, skill, total);
            }
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct FieldSettlement {
    pub(super) damage: f64,
    pub(super) boss_damage: f64,
    pub(super) heal: f64,
    pub(super) coins: f64,
    pub(super) deaths: u32,
    pub(super) killed: u32,
    pub(super) killed_in_total: u32,
    pub(super) leaked_in_total: u32,
    pub(super) total: u32,
    pub(super) leaks: Vec<Value>,
}

impl TeamField {
    pub(super) fn boss_owner(&self, attacker: Option<&Actor>, tile: Tile) -> Option<usize> {
        attacker.and_then(|a| a.field_owner)
            .or_else(|| self.owner_for_column(Some(f64::from(tile.1))))
    }

    pub(super) fn spawn_owner(&self, input: &Value, x: f64) -> usize {
        input["ownerPlayerId"]
            .as_str()
            .and_then(|id| self.players.iter().position(|p| p.id == id))
            .or_else(|| self.owner_for_column(Some(x)))
            .unwrap_or(0)
    }
}

impl Battle {
    /// Seat index in battle input order. Unowned actors fall back to the first seat.
    pub fn field_slot(&self, actor: usize) -> usize {
        self.actors[actor].field_owner.unwrap_or(0)
    }

    /// Player id resolved at deployment or spawn, including implicit spawn ownership.
    pub fn actor_player_id(&self, actor: usize) -> Option<&str> {
        let seat = self.actors.get(actor)?.field_owner?;
        self.field
            .players
            .get(seat)
            .map(|player| player.id.as_str())
    }

    pub fn player_slot(&self, player: &str) -> Option<usize> {
        self.field.players.iter().position(|seat| seat.id == player)
    }

    pub fn field_effects(&self, slot: usize) -> &PlayerEffects {
        self.field.players[slot].effects(&self.effects)
    }

    pub fn field_effects_mut(&mut self, slot: usize) -> &mut PlayerEffects {
        self.field.players[slot]
            .effects
            .as_mut()
            .unwrap_or(&mut self.effects)
    }

    /// Seat configuration and the actor index relative to that seat's starting roster.
    pub fn owner_effects(&self, actor: usize) -> Option<(&PlayerEffects, usize)> {
        let slot = self.actors[actor].field_owner?;
        let player = &self.field.players[slot];
        Some((self.field_effects(slot), actor - player.roster_start))
    }

    /// Mutable seat configuration and the actor index relative to that seat's starting roster.
    pub fn owner_effects_mut(&mut self, actor: usize) -> Option<(&mut PlayerEffects, usize)> {
        let slot = self.actors[actor].field_owner?;
        let local = actor - self.field.players[slot].roster_start;
        Some((self.field_effects_mut(slot), local))
    }

    pub fn player_effect_roster(&self, slot: usize) -> (&PlayerEffects, std::ops::Range<usize>) {
        let effects = self.field_effects(slot);
        let player = &self.field.players[slot];
        (effects, player.roster_start..player.roster_end)
    }

    /// Seat effects and starting roster ranges in player input order.
    pub fn player_effect_rosters(
        &self,
    ) -> impl Iterator<Item = (&PlayerEffects, std::ops::Range<usize>)> {
        (0..self.field.players.len()).map(|slot| self.player_effect_roster(slot))
    }

    pub(super) fn owner_deployment_sp(&self, actor: usize) -> f64 {
        self.owner_effects(actor)
            .map_or(0., |(effects, local)| effects.deployment_sp(local))
    }

    /// Hit modifiers of this unit in its seat's effects, bench arrivals included.
    pub fn unit_hit_modifiers(&self, actor: usize) -> HitModifiers {
        self.owner_effects(actor)
            .map_or_else(HitModifiers::default, |(effects, local)| {
                effects.hit_modifiers(local)
            })
    }

    /// Apply a signed DP adjustment to this unit's seat, or to every seat for a field-wide effect.
    pub fn add_dp(&mut self, unit: impl Into<Option<usize>>, amount: f64) {
        if !amount.is_finite() || amount == 0. {
            return;
        }
        let slots = unit.into().map_or(0..self.field.players.len(), |i| {
            let slot = self.field_slot(i);
            slot..slot + 1
        });
        let max = self.dp_max;
        for slot in slots {
            let floor = self.field.players[slot].dp_floor;
            let dp = self.field_dp_mut(slot);
            *dp = (*dp + amount).min(max).max(floor);
        }
    }

    /// Check affordability and deduct from this unit's seat together.
    pub fn spend_dp(&mut self, unit: usize, cost: f64, tolerance: f64) -> bool {
        if !cost.is_finite() || cost < 0. {
            return false;
        }
        if !self.can_afford(unit, cost, tolerance) {
            return false;
        }
        let slot = self.field_slot(unit);
        let floor = self.field.players[slot].dp_floor;
        let dp = self.field_dp_mut(slot);
        *dp = (*dp - cost).max(floor);
        true
    }

    pub fn can_afford(&self, unit: usize, cost: f64, tolerance: f64) -> bool {
        let slot = self.field_slot(unit);
        self.field_dp(slot) - self.field.players[slot].dp_floor + tolerance >= cost
    }

    /// Natural recovery runs at half speed below zero DP.
    pub fn dp_recovery(&self, slot: usize) -> f64 {
        self.dp_rate * if self.field_dp(slot) < 0. { 0.5 } else { 1. }
    }

    pub fn available_dp(&self, unit: usize) -> f64 {
        self.field_dp(self.field_slot(unit))
    }

    pub(super) fn field_dp(&self, slot: usize) -> f64 {
        if slot == 0 {
            self.dp
        } else {
            self.field.players[slot].dp
        }
    }

    pub(super) fn field_dp_mut(&mut self, slot: usize) -> &mut f64 {
        if slot == 0 {
            &mut self.dp
        } else {
            &mut self.field.players[slot].dp
        }
    }

    // Assign natural leaks by exit position and timeouts by spawn owner.
    pub(super) fn record_field_leak(&mut self, enemy: usize, timeout: bool) {
        let a = &self.actors[enemy];
        let slot = if timeout {
            self.field_slot(enemy)
        } else {
            self.field
                .owner_for_column(Some(a.x.round()))
                .unwrap_or_else(|| self.field_slot(enemy))
        };
        if let Some(entry) = self.leaks.last().cloned() {
            let settlement = &mut self.field.players[slot].settlement;
            settlement.leaks.push(entry);
            settlement.leaked_in_total += u32::from(a.in_total);
        }
    }

    pub(super) fn install_field_accounting(&mut self) {
        if self.field.players.len() == 1 {
            return;
        }
        self.hooks
            .on_modifier_applied
            .on(i32::MAX, false, |b, source, _, _, _, modifier| {
                if let hooks::AppliedModifier::Heal { hp_restored, .. } = modifier
                    && let Some(slot) = source
                        .and_then(|i| b.actors[i].field_owner.filter(|_| !b.actors[i].is_enemy()))
                {
                    b.field.players[slot].settlement.heal += hp_restored;
                }
            });
        self.hooks
            .on_death_context
            .on(i32::MAX, false, |b, unit, reason, killer, _| {
                if reason != DeathReason::Killed {
                    return;
                }
                let a = &b.actors[unit];
                if a.is_enemy() {
                    let slot = b.field_slot(unit);
                    b.field.players[slot].settlement.killed += u32::from(a.counted);
                    b.field.players[slot].settlement.killed_in_total += u32::from(a.in_total);
                    let bounty = &a.spawn_input()["bounty"];
                    let coins = num(bounty, "coins", 0.);
                    if coins.is_finite() && coins > 0. {
                        let payee = killer
                            .filter(|&i| !b.actors[i].uid.is_null())
                            .and_then(|i| b.actors[i].field_owner)
                            .or_else(|| b.field.owner_for_column(Some(f64::from(a.tile().1))));
                        if let Some(slot) = payee {
                            b.field.players[slot].settlement.coins += coins;
                        }
                    }
                } else if a.op.is_some()
                    && a.token.is_none()
                    && let Some(slot) = a.field_owner
                {
                    b.field.players[slot].settlement.deaths += 1;
                }
            });
    }
}

impl Battle {
    pub(super) fn field_result(&self, slot: usize) -> Value {
        let p = &self.field.players[slot];
        let (
            killed,
            total,
            killed_in_total,
            leaked_in_total,
            leaks,
            coins,
            damage,
            heal,
            deaths,
        ) = if self.field.players.len() == 1 {
            (
                self.killed,
                self.total,
                self.killed_in_total,
                self.leaked_in_total,
                &self.leaks,
                self.coins,
                self.damage,
                self.heal,
                self.deaths,
            )
        } else {
            let s = &p.settlement;
            (
                s.killed,
                s.total,
                s.killed_in_total,
                s.leaked_in_total,
                &s.leaks,
                s.coins,
                s.damage,
                s.heal,
                s.deaths,
            )
        };
        let effects = self.field_effects(slot);
        let mut result = json!({
            "killed": killed, "total": total, "leaked": leaks,
            "perfect": !leaks.iter().any(|leak| leak["counted"] != false),
            "killedInTotal": killed_in_total, "leakedInTotal": leaked_in_total,
            "layerGains": effects.layer_gains(), "coins": coins, "damageDealt": damage,
            "bossDamage": p.settlement.boss_damage, "healingDone": heal, "deaths": deaths,
            "resolved": total.min(killed_in_total + leaked_in_total)
        });
        // The temporary layers still held at the end (opening, kills, items), for the conversions at settlement.
        if !effects.layers.temp_layers().is_empty() {
            result["tempLayerGains"] = json!(effects.layers.temp_layers());
        }
        result
    }
    // Replace SP and charges without firing the skill.
    pub(super) fn set_total_skill_points(&mut self, i: usize, skill: &SkillContent, total: f64) {
        let actor = &mut self.actors[i];
        if skill.kind == SkillKind::Passive
            || actor.active
                && matches!(
                    skill.kind,
                    SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                )
        {
            return;
        }
        actor.sp = 0.;
        actor.charges = 0;
        if actor.sp_cost(skill) <= 0. {
            actor.charges = skill.charges;
        } else {
            self.gain_skill_points(
                i,
                total.max(0.),
                SpSource::Init,
                SpGainOptions {
                    ignore_lock: true,
                    silent: true,
                },
            );
        }
    }
}

#[cfg(test)]
mod team_field_tests {
    use super::*;

    #[test]
    fn device_mapping_takes_priority_over_the_leaders_cell() {
        let spec = json!({"kind":"boss","seed":1,"stageId":"stage",
            "rect":{"r0":0,"r1":5,"c0":0,"c1":20},"boss":{"poolHp":1},"players":[
            {"playerId":"left","side":"L"}, {"playerId":"right","side":"R"}
        ]});
        let field = TeamField::from_input(&crate::spec_check::decode(&spec).unwrap()).unwrap();
        let mut device = Actor::new("probe".into(), (2, 5), Stats::default());
        device.fields.device = true;
        assert_eq!(field.boss_owner(Some(&device), (2, 13)), Some(1));
        device.field_owner = Some(0);
        assert_eq!(field.boss_owner(Some(&device), (2, 13)), Some(0));
    }

    #[test]
    fn owners_use_seat_order_while_final_fields_mirror_only_board_coordinates() {
        let spec = json!({"kind":"boss","seed":1,"stageId":"stage",
            "rect":{"r0":0,"r1":5,"c0":0,"c1":20},"boss":{"poolHp":1},"players":[
            {"playerId":"right","side":"R"},
            {"playerId":"left","side":"L"}
        ]});
        let field = TeamField::from_input(&crate::spec_check::decode(&spec).unwrap()).unwrap();
        assert_eq!(field.owner_for_column(Some(10.5)), Some(1));
        assert_eq!(field.owner_for_column(Some(11.)), Some(0));
        assert_eq!(field.owner_for_column(None), Some(0));
        assert!(field.players[0].on_board((2, 18)));
        assert!(!field.players[1].on_board((2, 18)));
        assert!(!field.players[0].on_board((1, 18)));
        assert_eq!(
            field.players[0].map_unit((9, 2), "RIGHT", false),
            ((2, 18), "LEFT")
        );
        assert_eq!(
            field.players[0].map_unit((9, 2), "RIGHT", true),
            ((9, 2), "RIGHT")
        );
        assert_eq!(
            field.players[1].map_unit((9, 2), "RIGHT", false),
            ((2, 2), "RIGHT")
        );
    }
}

#[derive(Default)]
pub(super) struct Roster {
    pub(super) allies: Vec<usize>,
    pub(super) pieces: Vec<usize>,
    pub(super) strikers: Vec<usize>,
    pub(super) stacking_speed: Vec<usize>,
}

impl Roster {
    pub(super) fn opening(actors: &[Actor]) -> Self {
        let mut roster = Self::default();
        for (i, a) in actors.iter().enumerate() {
            roster.register(i, a);
        }
        roster
    }

    pub(super) fn register(&mut self, i: usize, actor: &Actor) {
        self.allies.push(i);
        if actor.is_operator() {
            self.pieces.push(i);
            if actor.op.as_ref().is_some_and(|c| {
                c.talents.iter().any(|t| matches!(t, Talent::TimedAttackSpeed { .. }))
            }) {
                self.stacking_speed.push(i);
            }
        }
        if actor.attacks_allies() {
            self.strikers.push(i);
        }
    }
}

impl Battle {
    pub fn initial_roster(&self) -> impl Iterator<Item = usize> + use<> {
        0..self.n_ops
    }

    pub fn in_initial_roster(&self, i: usize) -> bool {
        i < self.n_ops
    }

    pub fn spawned_indices(&self) -> impl Iterator<Item = usize> + use<> {
        self.n_ops..self.actors.len()
    }

    pub fn roster_pieces(&self) -> impl Iterator<Item = (usize, &Actor)> {
        self.roster.pieces.iter().copied().filter_map(|i| {
            let a = &self.actors[i];
            (!a.removed).then_some((i, a))
        })
    }

    pub fn active_pieces(&self) -> impl Iterator<Item = (usize, &Actor)> {
        self.roster_pieces().filter(|(_, a)| a.alive)
    }

    pub fn seat_pieces(&self, seat: Option<usize>) -> impl Iterator<Item = (usize, &Actor)> {
        self.active_pieces().filter(move |(_, a)| a.field_owner == seat)
    }

    pub fn pieces_at_deploy(&self, initial: bool) -> impl Iterator<Item = (usize, &Actor)> {
        self.roster_pieces().filter(move |(_, a)| initial || a.alive)
    }
}
