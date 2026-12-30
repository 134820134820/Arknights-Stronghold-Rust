//! One independent game. Its chosen mode comes from GameData, inputs from MatchOptions and Seat.
//! To fork a pending decision clone the entire Flow, including queued events and the decision id.
use crate::{
    gamedata::GameData,
    player_state::{PlayerState, Seat},
    pool::{BondChoice, SharedItemPool, SharedPool, banned_chess_for_bonds, draw_disabled_bonds},
    waves::setup_match_waves,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use simcore_model::rng::{Rng, derive};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Phase {
    Lobby,
    InfoCheck,
    BandDraft,
    CustomCheck,
    BattleCheck,
    RoundStart,
    SpDraft,
    Prep,
    Combat,
    Unite,
    FinalAssault,
    HiddenCore,
    Settle,
    Result,
}

#[derive(Clone)]
pub struct MatchState {
    pub mode: String,
    pub difficulty: String,
    pub mode_id: String,
    pub seed: u32,
    pub is_solo: bool,
    pub stage_id: Option<String>,
    pub factions: Vec<String>,
    pub boss_id: Option<String>,
    pub hidden_boss_id: Option<String>,
    pub bond_choice: Option<BondChoice>,
    pub disabled_bonds: Vec<String>,
    pub static_inactive_bonds: Vec<String>,
    pub banned_chess: Vec<String>,
    pub phase: Phase,
    pub round: i32,
    pub elapsed_ms: u64,
    pub uid_seq: u64,
    pub ended: bool,
    pub sim_errors: u32,
    pub draft: Value,
    pub sp: Value,
    pub wave: crate::waves::RoundWaves,
    pub boss_waves: crate::waves::RoundWaves,
    pub boss_pairs: Value,
    pub boss_pairs_round: Option<i32>,
    pub last_results: Vec<(String, Value)>,
    pub unite_plan: Value,
    pub unite_result_view: Value,
    /// Life left to the team in the leader rounds. See `Match::team_life`.
    pub team_lp: Option<f64>,
    pub boss_pool: Value,
    pub hidden_layer_sum: f64,
    pub hidden_reached: bool,
    pub outcome: Value,
}

impl MatchState {
    pub(crate) fn inactive_bond_set(&self) -> BTreeSet<&str> {
        self.disabled_bonds
            .iter()
            .chain(&self.static_inactive_bonds)
            .map(String::as_str)
            .collect()
    }

    pub fn is_prep(&self) -> bool {
        self.phase == Phase::Prep
    }
}

#[derive(Clone)]
pub struct MatchRng {
    pub setup: Rng,
    pub shop: Rng,
    pub waves: Rng,
    pub draft: Rng,
    pub meta: Rng,
}
impl MatchRng {
    pub fn new(seed: u32) -> Self {
        let rng = |salt| Rng::new(derive(seed, salt));
        Self {
            setup: rng("setup"),
            shop: rng("shop"),
            waves: rng("waves"),
            draft: rng("draft"),
            meta: rng("meta"),
        }
    }
}

/// Difficulty, rules and version come from the selected season mode. The player supplies the roster.
#[derive(Default)]
pub struct MatchOptions {
    pub seed: u32,
}

#[derive(Clone)]
pub struct Match {
    /// The part of a co-op team that a lone seat stands for. What the rules count for the whole team, the layers
    /// of the hidden round and the lives lost in overtime, is scaled by it, and the first leader group is that
    /// team's.
    pub team_share: Option<f64>,
    pub gd: Arc<GameData>,
    pub state: MatchState,
    pub players: Vec<PlayerState>,
    pub rng: MatchRng,
    pub pool: SharedPool,
    pub item_pool: SharedItemPool,
    pub fields: Vec<String>,
    pub(crate) base_maps: Arc<crate::flow::infra::BaseMaps>,
    pub wave_setup: Arc<Value>,
    pub(crate) effect_dispatch: crate::effects_meta::EffectDispatch,
}

impl Match {
    /// Let the one seat of a co-op match stand for `share` of a team, above 0 and at most 1.
    pub fn set_team_share(&mut self, share: f64) -> Result<(), String> {
        if self.gd.is_solo() || self.players.len() != 1 || !(share > 0. && share <= 1.) {
            return Err("a team share needs a co-op match of one seat, above 0 and at most 1".into());
        }
        self.team_share = Some(share);
        Ok(())
    }

    /// Seats in the first leader group, a pair as long as the team has two seats. `seats` of them play here.
    pub(crate) fn first_leader_group(&self, seats: usize) -> usize {
        self.team_share.map_or(seats, |share| (1. / share).round().min(2.) as usize)
    }

    /// Activated layers and team life that this game's hidden round requires.
    pub fn hidden_limits(&self) -> (f64, f64) {
        let (layers, life) = crate::final_assault::hidden_limits(&self.gd);
        let share = self.team_share.unwrap_or(1.);
        (layers * share, life * share)
    }

    /// Whole lives this game's leader battle has cost by its overtime.
    pub(crate) fn overtime_lives(&self, time: f64) -> f64 {
        let start = Some(self.gd.boss_overtime_start(self.state.round));
        (self.gd.boss_overtime_due(time, start) * self.team_share.unwrap_or(1.)).floor()
    }

    /// A planning query has read-only access to all seats and pools. A real
    /// draw advances the stream even if the attempted plan returns None.
    pub(crate) fn draw_meta<T>(&mut self, plan: impl FnOnce(&Self, &mut Rng) -> T) -> T {
        let mut rng = self.rng.meta;
        let result = plan(self, &mut rng);
        self.rng.meta = rng;
        result
    }

    pub fn check_seats(gd: &GameData, count: usize) -> Result<(), String> {
        if !(1..=4).contains(&count) || (gd.is_solo() && count != 1) {
            return Err("expected one seat for solo, one to four for co-op".into());
        }
        Ok(())
    }

    pub fn new(gd: Arc<GameData>, options: MatchOptions, seats: Vec<Seat>) -> Result<Self, String> {
        Self::check_seats(&gd, seats.len())?;
        let mut seats = seats;
        seats.sort_by_key(|s| s.seat);
        let mut ids = BTreeSet::new();
        for (index, seat) in seats.iter().enumerate() {
            if seat.seat != index as i32 {
                return Err("seat indices must be distinct and consecutive from zero".into());
            }
            if seat.player_id.trim().is_empty() || !ids.insert(seat.player_id.as_str()) {
                return Err("player ids must be distinct and nonempty".into());
            }
        }
        let mut players = seats
            .into_iter()
            .map(|s| PlayerState::new(&gd, s))
            .collect::<Result<Vec<_>, _>>()?;
        let seed = options.seed;
        let mut rng = MatchRng::new(seed);
        let setup = setup_match_waves(&gd, &mut rng.setup);
        let bans = draw_disabled_bonds(&gd, &mut rng.setup);
        let off = bans
            .drawn
            .iter()
            .chain(&bans.static_off)
            .map(String::as_str)
            .collect();
        for ps in &mut players {
            ps.init_diy_stock(&gd, &off);
        }
        let pool = SharedPool::new(gd.clone(), &bans.banned);
        let item_pool = SharedItemPool::new(gd.clone());
        let state = MatchState {
            mode: if gd.is_solo() { "solo" } else { "coop" }.into(),
            difficulty: gd.difficulty().into_owned(),
            mode_id: gd.mode_id().into(),
            seed,
            is_solo: gd.is_solo(),
            stage_id: setup["stageId"].as_str().map(str::to_owned),
            factions: serde_json::from_value(setup["factions"].clone())
                .map_err(|e| e.to_string())?,
            boss_id: setup["bossId"].as_str().map(str::to_owned),
            hidden_boss_id: setup["hiddenBossId"].as_str().map(str::to_owned),
            bond_choice: bans.choice,
            disabled_bonds: bans.drawn,
            static_inactive_bonds: bans.static_off,
            banned_chess: bans.banned,
            phase: Phase::Lobby,
            round: 0,
            elapsed_ms: 0,
            uid_seq: 0,
            ended: false,
            sim_errors: 0,
            draft: Value::Null,
            sp: Value::Null,
            wave: Value::Null.into(),
            boss_waves: Value::Null.into(),
            boss_pairs: Value::Null,
            boss_pairs_round: None,
            last_results: vec![],
            unite_plan: Value::Null,
            unite_result_view: Value::Null,
            team_lp: None,
            boss_pool: Value::Null,
            hidden_layer_sum: 0.,
            hidden_reached: false,
            outcome: Value::Null,
        };
        Ok(Self {
            team_share: None,
            base_maps: Arc::new(crate::flow::infra::BaseMaps::new(&gd, &state)),
            gd,
            state,
            players,
            rng,
            pool,
            item_pool,
            fields: vec![],
            wave_setup: setup.into(),
            effect_dispatch: Default::default(),
        })
    }

    /// Apply a revealed ban set before populating inventories. Rebuilds the shared and DIY stock.
    pub fn set_disabled_bonds(&mut self, mut disabled: Vec<String>) {
        disabled.sort();
        disabled.dedup();
        self.state.disabled_bonds = disabled;
        if self
            .state
            .bond_choice
            .as_ref()
            .is_some_and(|choice| choice.picked.is_none())
        {
            self.state.bond_choice = None;
        }
        let state = &mut self.state;
        state.banned_chess = banned_chess_for_bonds(
            &self.gd,
            &state.disabled_bonds,
            &state.static_inactive_bonds,
        );
        self.pool = SharedPool::new(self.gd.clone(), &state.banned_chess);
        let off = state.inactive_bond_set();
        for player in &mut self.players {
            player.init_diy_stock(&self.gd, &off);
        }
    }
}
