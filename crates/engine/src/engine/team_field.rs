use super::*;
use simcore_model::battle_spec::place_on_ranged;

// The deployable board, and the row offset of the boss field.
const BOARD_ROWS: (i32, i32) = (9, 12);
const BOARD_COLS: (i32, i32) = (2, 10);
const BOSS_ROW_OFFSET: i32 = -7;

// Players in this battle, in input order.
#[derive(Debug)]
pub(super) struct TeamField {
    pub players: Vec<FieldPlayer>,
    multi_final: bool,
}

#[derive(Debug)]
pub(super) struct FieldPlayer {
    pub id: String,
    arena_row_offset: i32,
    pub(super) roster_start: usize,
    pub(super) roster_end: usize,
    pub(super) effects: Option<PlayerEffects>,
    bench: Vec<BenchPiece>,
    bench_player: Option<Rc<Value>>,
    pub(super) dp: f64,
    pub(super) settlement: FieldSettlement,
    mirror: bool,
    absolute: bool,
    col_offset: i32,
    row_offset: Option<i32>,
    final_field: bool,
}

#[derive(Clone, Debug)]
pub(super) struct BenchPiece {
    input: Value,
    loadout: Value,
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
        resolved: &Value,
        effects: &Value,
    ) -> SimResult<()> {
        let inputs = list(&player["bench"]);
        let rows = list(resolved);
        if inputs.len() != rows.len() {
            return Err(format!("missing bench loadouts for {}", self.id));
        }
        self.bench_player = (!inputs.is_empty()).then(|| Rc::new(player.clone()));
        self.bench = inputs
            .iter()
            .zip(rows)
            .map(|(input, row)| {
                let ranged = effects["units"][input["chessId"].as_str().unwrap_or_default()]
                    ["position"]
                    == "RANGED"
                    || row["definition"]["position"] == "RANGED";
                BenchPiece {
                    melee: !ranged,
                    ranged: ranged || place_on_ranged(&row["definition"]),
                    input: input.clone(),
                    loadout: row.clone(),
                }
            })
            .collect();
        Ok(())
    }
}

impl TeamField {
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
                    bench: Vec::new(),
                    bench_player: None,
                    dp: spec.dp_init,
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
    /// A bond effect replaces a downed operator with the hand piece at `bench_slot`. The piece keeps its own
    /// loadout, equipment and identity, and takes the fallen operator's facing.
    pub fn spawn_bench_operator(
        &mut self,
        fallen: usize,
        bench_slot: usize,
        tile: Tile,
    ) -> Option<usize> {
        let old = self.actors.get(fallen)?;
        let owner = old.field_owner?;
        if !old.is_waiting_operator()
            || !self.grid.inside(tile)
            || self.reserved(tile, Some(fallen))
        {
            return None;
        }
        let bench = &self.field.players[owner].bench;
        let Some(piece) = bench
            .iter()
            .find(|piece| piece.input["idx"].as_u64() == Some(bench_slot as u64))
        else {
            self.fault
                .get_or_insert_with(|| format!("missing hand loadout for slot {bench_slot}"));
            return None;
        };
        if !self.bench_piece_can_join(piece, tile) {
            return None;
        }
        let piece = piece.clone();
        self.replace_with_bench_piece(fallen, owner, tile, &piece)
    }

    /// A piece joins once (its actor stays in the encounter after it falls), and only on a tile it may stand on.
    fn bench_piece_can_join(&self, piece: &BenchPiece, tile: Tile) -> bool {
        !self
            .actors
            .iter()
            .any(|a| !a.is_enemy() && a.uid == piece.input["uid"])
            && (piece.ranged && self.grid.can_stand_ranged(tile)
                || piece.melee && self.grid.can_stand(tile))
    }

    /// Search the bench from the right for
    /// a piece with a matching bond that
    /// can deploy on the carrier's tile.
    /// The replacement inherits the tile
    /// and facing and retains its own equipment
    /// and identity. If no piece qualifies,
    /// the carrier stays. The simulation
    /// removes a replaced carrier for the
    /// rest of the battle and omits the
    /// special Harmony match for core bonds.
    pub fn summon_from_bench(&mut self, holder: usize, required: &[String]) -> Option<usize> {
        let seat = self.actors.get(holder)?.field_owner?;
        let tile = self.actors[holder].home_tile();
        let player = &self.field.players[seat];
        if !self.grid.inside(tile) || self.reserved(tile, Some(holder)) {
            return None;
        }
        let piece = player
            .bench
            .iter()
            .rev()
            .filter(|piece| {
                // Any one of the listed bonds qualifies the replacement.
                required
                    .iter()
                    .any(|id| list(&piece.input["bonds"]).iter().any(|b| b == id))
                    && self.bench_piece_can_join(piece, tile)
            })
            .max_by_key(|piece| piece.input["idx"].as_i64())?;
        let piece = piece.clone();
        self.replace_with_bench_piece(holder, seat, tile, &piece)
    }

    /// Deploy a bench piece on the tile and with the facing of the operator it replaces.
    fn replace_with_bench_piece(
        &mut self,
        replaced: usize,
        seat: usize,
        tile: Tile,
        piece: &BenchPiece,
    ) -> Option<usize> {
        let dir = self.actors[replaced].dir.clone();
        let mut actor =
            self.prepare_hand_actor(seat, tile, dir.as_str(), &piece.loadout, &piece.input)?;
        let effects = self.bench_effects.clone()?;
        actor.apply_equipment_bonds(&piece.input, &effects);
        self.actors[replaced].removed = true;
        let unit = self.deploy_hand_actor(actor, &piece.input);
        if unit.is_none() {
            self.actors[replaced].removed = false;
        }
        unit
    }

    fn prepare_hand_actor(
        &mut self,
        seat: usize,
        tile: Tile,
        dir: &str,
        row: &Value,
        input: &Value,
    ) -> Option<Actor> {
        if !row.is_object() {
            return None;
        }
        let content = match (self.registry.unit)(row, "full") {
            Ok(content) => content,
            Err(reason) => {
                self.fault.get_or_insert(reason);
                return None;
            }
        };
        let definition = &row["definition"];
        let mut actor = Actor::from_unit(
            Rc::new(content),
            tile,
            definition["name"].clone(),
            &self.buff_seq,
        );
        actor.fields.dir = dir.into();
        actor.uid = input["uid"].clone();
        actor.field_owner = Some(seat);
        actor.fields.bonds.extend(
            resolved_unit_bonds(definition)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned),
        );
        if let Some(init) = actor.op.as_ref().and_then(|c| c.init_actor_state) {
            init(&mut actor.fields.content);
        }
        if let Err(reason) = token_content::attach(
            std::slice::from_mut(&mut actor),
            &[],
            std::slice::from_ref(row),
            &[],
        ) {
            self.fault.get_or_insert(reason);
            return None;
        }
        Some(actor)
    }

    fn deploy_hand_actor(&mut self, actor: Actor, input: &Value) -> Option<usize> {
        let unit = self.actors.len();
        let ground = actor
            .op
            .as_ref()
            .is_some_and(|op| op.deployment_position == Some(DeploymentPosition::Melee));
        self.push_actor(actor);
        self.operator_end = unit + 1;
        // Roster-wide talents apply when a unit is made: the new piece hands its own to the seat's operators
        // and takes those of the pieces already there.
        let seat = self.actors[unit].field_owner;
        if let Some(content) = self.actors[unit].op.clone() {
            for talent in content
                .talents
                .iter()
                .filter(|t| matches!(t, Talent::RosterPermanent { .. }))
            {
                for target in &mut self.actors {
                    if target.field_owner == seat && target.is_operator() {
                        target.put_roster_talent(talent, unit);
                    }
                }
            }
        }
        let held: Vec<_> = (0..unit)
            .filter(|&i| {
                let a = &self.actors[i];
                a.field_owner == seat && a.is_operator() && !a.removed
            })
            .filter_map(|i| self.actors[i].op.clone().map(|content| (i, content)))
            .collect();
        for (holder, content) in held {
            for talent in content
                .talents
                .iter()
                .filter(|t| matches!(t, Talent::RosterPermanent { .. }))
            {
                self.actors[unit].put_roster_talent(talent, holder);
            }
        }
        self.schedule_talent_auras(unit);
        self.install_unit(unit);
        self.install_actor_hooks(unit);
        if !self.install_late_garrisons(unit, input) {
            self.actors[unit].removed = true;
            self.remove_actor_handlers(unit);
            return None;
        }
        if !self.deploy(unit, false) {
            self.actors[unit].removed = true;
            self.remove_actor_handlers(unit);
            return None;
        }
        self.add_board_piece(unit);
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
        self.bench_effects.is_some() && self.registry.late_garrisons.is_some()
    }

    /// Run the content installer after the kit is installed and before the first deployment.
    fn install_late_garrisons(&mut self, unit: usize, input: &Value) -> bool {
        let seat = self.field_slot(unit);
        let (Some(install), Some(player), Some(data)) = (
            self.registry.late_garrisons,
            self.field.players[seat].bench_player.clone(),
            self.bench_effects.clone(),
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
                    actor.respawn =
                        now + (unit.stats.respawn_time * actor.mul(Attr::RedeployMul)).max(0.);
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
            let dp = self.field_dp_mut(slot);
            *dp = (*dp + amount).min(max).max(0.);
        }
    }

    /// Check affordability and deduct from this unit's seat together.
    pub fn spend_dp(&mut self, unit: usize, cost: f64, tolerance: f64) -> bool {
        if !cost.is_finite() || cost < 0. {
            return false;
        }
        let dp = self.field_dp_mut(self.field_slot(unit));
        if *dp + tolerance < cost {
            return false;
        }
        *dp = (*dp - cost).max(0.);
        true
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
                if reason == DeathReason::Leak {
                    b.record_field_leak(unit, false);
                    return;
                }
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
                        // Pay the bounty to the killer's owner, then the bound owner, then the tile's owner.
                        let payee = killer
                            .filter(|&i| !b.actors[i].is_enemy())
                            .and_then(|i| b.actors[i].field_owner)
                            .or_else(|| match bounty["ownerPlayerId"].as_str() {
                                Some(id) => b.field.players.iter().position(|p| p.id == id),
                                None => a.field_owner,
                            })
                            .or_else(|| b.field.owner_for_column(Some(a.x.round())));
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
            boss_damage,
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
                self.final_phase
                    .as_ref()
                    .map_or(0., |phase| phase.credited_damage),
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
                s.boss_damage,
            )
        };
        let effects = self.field_effects(slot);
        let mut result = json!({
            "killed": killed, "total": total, "leaked": leaks,
            "perfect": !leaks.iter().any(|leak| leak["counted"] != false),
            "killedInTotal": killed_in_total, "leakedInTotal": leaked_in_total,
            "layerGains": effects.layer_gains(), "coins": coins, "damageDealt": damage,
            "bossDamage": boss_damage, "healingDone": heal, "deaths": deaths,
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
