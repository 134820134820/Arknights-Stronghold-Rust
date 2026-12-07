use crate::{
    flow::infra::EffectEvent,
    gamedata::GameData,
    player_state::{PlayerState, Seat},
    pool::{BondChoice, SharedItemPool, SharedPool, draw_disabled_bonds},
    scheduler::VirtualScheduler,
    waves::setup_match_waves,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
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

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchState {
    pub mode: String,
    pub difficulty: String,
    pub mode_id: String,
    pub seed: u32,
    pub version: Option<String>,
    pub is_solo: bool,
    pub timer_scale: f64,
    pub battle_prefix: String,
    pub lone_human: bool,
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
    pub deadline: f64,
    pub overtime_at: f64,
    pub uid_seq: u64,
    pub ended: bool,
    pub disposed: bool,
    pub setup_revision: u32,
    pub setup_vote: Value,
    pub errors: Vec<Value>,
    pub error_count: u32,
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
    pub team_lp: Option<f64>,
    pub boss_pool: Value,
    pub hidden_layer_sum: f64,
    pub hidden_reached: bool,
    pub outcome: Value,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub rules: Value,
    // Trace fields belonging to later stages and platform metadata.
    #[serde(flatten)]
    pub deferred: Map<String, Value>,
}

impl MatchState {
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

#[derive(Clone, Debug)]
pub enum MatchEvent {
    Flow(crate::flow::phases::FlowEvent),
    PhaseDeadline,
    FinishSpDraft,
    PrepReady,
}

fn base36(n: u32) -> String {
    let d = char::from_digit(n % 36, 36).unwrap();
    if n < 36 {
        d.to_string()
    } else {
        format!("{}{d}", base36(n / 36))
    }
}

#[derive(Default)]
pub struct MatchOptions {
    pub seed: u32,
    pub solo: bool,
    pub difficulty: String,
    pub version: Option<String>,
    pub timer_scale: Option<f64>,
    pub match_no: Option<u32>,
    pub solo_unlimited: bool,
    pub now: Option<f64>,
    pub rules: Value,
    pub diy_kitted: Option<BTreeSet<String>>,
}

#[derive(Clone)]
pub struct Match {
    pub gd: Arc<GameData>,
    pub state: MatchState,
    pub restrict_shop_during_offers: bool,
    pub players: Vec<PlayerState>,
    pub rng: MatchRng,
    pub pool: SharedPool,
    pub item_pool: SharedItemPool,
    pub clock: VirtualScheduler<MatchEvent>,
    pub fields: Vec<String>,
    pub wave_setup: Value,
    pub solo_unlimited: bool,
    pub phase_timer: Option<u64>,
    pub effect_events: Vec<EffectEvent>,
    pub meta_registry: crate::effects_meta::MetaRegistry,
    pub(crate) effect_dispatch: crate::effects_meta::EffectDispatch,
}

impl Match {
    pub fn new(gd: Arc<GameData>, options: MatchOptions, seats: Vec<Seat>) -> Result<Self, String> {
        let mut seen = BTreeSet::new();
        let mut players: Vec<_> = seats
            .into_iter()
            .filter(|s| seen.insert(s.player_id.clone()))
            .map(|s| PlayerState::new(&gd, s, &options.rules, options.diy_kitted.as_ref()))
            .collect::<Result<_, _>>()?;
        if players.is_empty() {
            return Err("Match: seats required".into());
        }
        players.sort_by_key(|s| s.seat);
        let seed = if options.seed != 0 { options.seed } else { 1 };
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
            ps.box_seed = (seed as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (ps.seat as u64).wrapping_add(1);
            ps.init_diy_stock(&gd, &off);
        }
        let pool = SharedPool::new(gd.clone(), &bans.banned);
        let item_pool = SharedItemPool::new(gd.clone());
        let mut prefix = base36(seed);
        if let Some(n) = options.match_no.filter(|n| *n > 0) {
            prefix.push('-');
            prefix.push_str(&base36(n));
        }
        let mut state = MatchState {
            mode:if options.solo {"solo"} else {"coop"}.into(),
            difficulty:if options.difficulty.is_empty() { gd.difficulty().into_owned() } else { options.difficulty }, mode_id:gd.mode_id().into(), seed, version:options.version,
            is_solo:options.solo || gd.is_solo(),
            timer_scale:options.timer_scale.filter(|n| n.is_finite() && *n >= 0.).unwrap_or(1.),
            battle_prefix:prefix, lone_human:players.len() == 1,
            stage_id:setup["stageId"].as_str().map(str::to_owned),
            factions:serde_json::from_value(setup["factions"].clone()).map_err(|e| e.to_string())?,
            boss_id:setup["bossId"].as_str().map(str::to_owned),
            hidden_boss_id:setup["hiddenBossId"].as_str().map(str::to_owned),
            bond_choice:bans.choice, disabled_bonds:bans.drawn, static_inactive_bonds:bans.static_off, banned_chess:bans.banned,
            phase:Phase::Lobby, round:0, deadline:0., overtime_at:0., uid_seq:0, ended:false, disposed:false,
            setup_revision:0, setup_vote:Value::Null, errors:vec![], error_count:0, sim_errors:0,
            draft:Value::Null, sp:Value::Null, wave:Value::Null.into(), boss_waves:Value::Null.into(), boss_pairs:Value::Null,
            boss_pairs_round:None, last_results:vec![], unite_plan:Value::Null, unite_result_view:Value::Null,
            team_lp:None, boss_pool:Value::Null, hidden_layer_sum:0., hidden_reached:false, outcome:Value::Null,
            rules:options.rules,
            deferred: json!({"cs":null,"vs":null,"requireCs":false,"offers":[],"offerWin":[],"_offerResume":null,"offerSeq":0,
                "hostId":null,"test":false,"_battleSeq":0,"paused":false,"_pausedAt":0,"pausedMs":0,
                "_bossClockOn":false,"_setupVoteSeq":0,"_rerollStartAt":[],"_prepEndQueued":false,"_uniteLeftKey":null,
                "_uniteBounds":null}).as_object().unwrap().clone(),
        };
        let clock = options.now.map_or_else(VirtualScheduler::default, |at| {
            VirtualScheduler::new(at, true)
        });
        state
            .deferred
            .insert("startedAt".into(), json!(clock.now()));
        Ok(Self {
            gd,
            state,
            players,
            rng,
            pool,
            item_pool,
            clock,
            fields: vec![],
            wave_setup: setup,
            solo_unlimited: options.solo_unlimited,
            phase_timer: None,
            effect_events: vec![],
            restrict_shop_during_offers: false,
            meta_registry: Default::default(),
            effect_dispatch: Default::default(),
        })
    }
}
