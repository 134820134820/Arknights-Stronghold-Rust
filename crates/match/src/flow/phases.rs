// Player decisions pause all scheduled transitions.
use super::common::ROUND_START;
use crate::{
    array, int,
    match_state::{Match, Phase},
    shuffle,
    waves::build_normal_wave,
};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecisionKind {
    BondGroup,
    InfoReady,
    Band,
    DiyBring,
    Card,
    Prep,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Decision {
    pub id: u64,
    /// Index into the match's seat-ordered players.
    pub seat: usize,
    pub kind: DecisionKind,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum FlowEvent {
    StartRound,
    AfterRoundStart,
    AfterSettle,
    FinishPrep,
    EndInfo,
    EndBand,
    DiyTurn(usize),
    EndCustom,
    PrepTurn {
        seat: usize,
        round: i32,
    },
    RunFields,
    AfterCombat,
    FinishUnite,
    AfterBoss {
        hidden: bool,
        victory: bool,
        eligible: bool,
    },
}

#[derive(Debug)]
pub enum Boundary<'a> {
    Decision(Decision),
    Battle(&'a [simcore::field::FieldInput]),
    Result(&'a Value),
}

/// A virtual clock pauses on every pending decision. Repeated advance calls
/// return that same decision until the caller provides an accepted action.
#[derive(Clone)]
pub struct Flow {
    pub game: Match,
    /// Only Flow queues transitions. Delays belong to non-interactive game phases.
    pending: std::collections::VecDeque<(u32, FlowEvent)>,
    pub(crate) decision: Option<Decision>,
    decision_seq: u64,
    pub(crate) specs: Vec<simcore::field::FieldInput>,
    pub(crate) battle_pending: bool,
    pub(crate) unite_result: crate::fields::BattleResult,
    pub(crate) result: Value,
}

impl Match {
    /// Income for every given seat first, then their round-start effects.
    pub fn start_round_seats(&mut self, alive: &[usize]) {
        let m = self;
        let round = m.state.round;
        for &seat in alive {
            m.start_player_round(seat, round);
        }
        for &seat in alive {
            m.emit_effect(seat, "onRoundStart", json!({"round":round}));
        }
        for seat in 0..m.players.len() {
            if !m.players[seat].alive {
                m.dispatch_eliminated(seat, "onRoundStart", json!({"round":round}));
            }
        }
        for &seat in alive {
            m.recompute_player(seat);
        }
    }
}

impl Flow {
    pub fn new(game: Match) -> Result<Self, String> {
        if game.state.phase != Phase::Lobby || !(1..=4).contains(&game.players.len()) {
            return Err("flow needs a new virtual match with 1–4 seats".into());
        }
        Ok(Self::resume(game))
    }

    fn resume(game: Match) -> Self {
        Self {
            game,
            pending: Default::default(),
            decision: None,
            decision_seq: 0,
            specs: Vec::new(),
            battle_pending: false,
            unite_result: Default::default(),
            result: Value::Null,
        }
    }

    /// Apply one action to a match restored from outside. Nothing queued behind the decision runs and no wave is
    /// drawn; `end` also closes this preparation.
    pub fn observed_action(
        game: Match,
        seat: usize,
        kind: DecisionKind,
        action: &Value,
    ) -> Result<Match, String> {
        if seat >= game.players.len() {
            return Err("invalid seat".into());
        }
        let mut flow = Self::resume(game);
        flow.request(seat, kind);
        flow.step(flow.decision_seq, action)?;
        if kind == DecisionKind::Prep && flow.game.players[seat].ready {
            flow.apply_prep_end();
        }
        Ok(flow.game)
    }

    pub fn advance(&mut self) -> Result<Boundary<'_>, String> {
        if self.game.state.phase == Phase::Lobby {
            self.enter_info_check();
        }
        while self.decision.is_none() && !self.battle_pending && !self.game.state.ended {
            let (delay, event) = self
                .pending
                .pop_front()
                .ok_or("match stopped before a decision or result")?;
            self.game.state.elapsed_ms += u64::from(delay);
            self.advance_event(event)?;
        }
        let state = &self.game.state;
        if state.sim_errors != 0 || state.outcome["reason"] == "error" {
            return Err(format!(
                "round {} {:?}: {} battle errors",
                state.round, state.phase, state.sim_errors
            ));
        }
        Ok(if let Some(request) = self.decision {
            Boundary::Decision(request)
        } else if self.battle_pending {
            Boundary::Battle(&self.specs)
        } else {
            Boundary::Result(&self.result)
        })
    }

    /// Apply a complete layout at the current preparation decision.
    /// Clone the returned flow to play several battles from the same position.
    /// An unchanged layout is an error. End preparation explicitly when ready.
    pub fn arranged(mut self, layout: Value) -> Result<Self, String> {
        let d = self
            .decision
            .filter(|d| d.kind == DecisionKind::Prep)
            .ok_or("layout requires prep")?;
        let steps = self.game.plan_layout(d.seat, &layout)?;
        if steps.is_empty() {
            return Err(
                "layout already matches the board. Choose another action or explicitly end prep."
                    .into(),
            );
        }
        for step in steps {
            let Boundary::Decision(next) = self.advance()? else {
                return Err("layout crossed a decision boundary".into());
            };
            if next.kind != d.kind || next.seat != d.seat {
                return Err("seat or phase changed during layout".into());
            }
            self.step(next.id, &step.action())?;
        }
        Ok(self)
    }

    pub fn step(&mut self, id: u64, action: &Value) -> Result<(), String> {
        let d = self
            .decision
            .filter(|d| d.id == id)
            .ok_or("stale match decision")?;
        let args = action.as_array().ok_or("expected an action array")?;
        let cmd = args
            .first()
            .and_then(Value::as_str)
            .ok_or("expected an action name")?;
        match (d.kind, cmd) {
            (DecisionKind::BondGroup, "pickBondGroup") if args.len() == 2 => {
                let idx = action[1]
                    .as_u64()
                    .filter(|&n| n <= 1)
                    .ok_or("invalid bond group")?;
                self.pick_bond_group(idx as usize);
                self.check_info(d.seat);
            }
            (DecisionKind::InfoReady, "infoReady") if args.len() == 1 => {
                self.game.players[d.seat].info_ready = true;
                self.check_info(d.seat + 1);
            }
            (DecisionKind::Band, "pickBand") if args.len() == 2 => {
                let band = action[1].as_str().ok_or("invalid band")?;
                if !self.game.gd.band_allowed(band) || self.game.band_taken(d.seat, band) {
                    return Err("unavailable band".into());
                }
                self.apply_band(d.seat, band);
            }
            (DecisionKind::Band, "skipBand") if args.len() == 1 => self.skip_band(d.seat)?,
            (DecisionKind::DiyBring, "pickDiy") if args.len() == 2 => {
                let slots: Vec<String> = serde_json::from_value(action[1].clone())
                    .map_err(|_| "expected DIY slot list")?;
                self.confirm_diy_bring(d.seat, slots)?;
                self.queue_next_diy(d.seat + 1);
            }
            (DecisionKind::Card, "pickCard") if args.len() == 2 => {
                let index = args[1]
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or("invalid card index")?;
                self.game
                    .pick_sp_card(d.seat, index)
                    .map_err(|e| e.to_string())?;
                self.request_card();
            }
            (DecisionKind::Prep, _) => self
                .game
                .step_preparation(d.seat, action)
                .map_err(|e| e.to_string())?,
            _ => return Err("action does not match decision".into()),
        }
        if self.decision == Some(d) {
            self.decision = None;
        }
        if d.kind == DecisionKind::Prep {
            if !self.game.players[d.seat].ready {
                self.request(d.seat, DecisionKind::Prep);
            } else if self.game.alive_players().all(|p| p.ready) {
                self.queue(0, FlowEvent::FinishPrep);
            }
        }
        Ok(())
    }

    pub(crate) fn request(&mut self, seat: usize, kind: DecisionKind) {
        self.decision_seq += 1;
        self.decision = Some(Decision {
            id: self.decision_seq,
            seat,
            kind,
        });
    }

    pub(crate) fn queue(&mut self, ms: u32, event: FlowEvent) {
        self.pending.push_back((ms, event));
    }

    fn advance_event(&mut self, event: FlowEvent) -> Result<(), String> {
        match event {
            FlowEvent::EndInfo => self.enter_band_draft(),
            FlowEvent::EndBand => self.finish_band_draft(),
            FlowEvent::DiyTurn(seat) => self.request(seat, DecisionKind::DiyBring),
            FlowEvent::EndCustom => self.enter_battle_check(),
            FlowEvent::StartRound => self.start_round(1),
            FlowEvent::AfterRoundStart => self.after_round_start(),
            FlowEvent::PrepTurn { seat, round } => self.prep_turn(seat, round),
            FlowEvent::FinishPrep => self.finish_prep()?,
            FlowEvent::RunFields => self.battle_pending = true,
            FlowEvent::AfterCombat => self.after_combat()?,
            FlowEvent::FinishUnite => self.finish_unite()?,
            FlowEvent::AfterBoss {
                hidden,
                victory,
                eligible,
            } => self.after_boss(hidden, victory, eligible),
            FlowEvent::AfterSettle => self.after_settle(),
        }
        Ok(())
    }

    pub(crate) fn player_index(&self, id: &str) -> Option<usize> {
        self.game.players.iter().position(|p| p.player_id == id)
    }

    pub(crate) fn alive_seats(&self) -> Vec<usize> {
        self.game
            .players
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.alive.then_some(i))
            .collect()
    }

    fn enter_info_check(&mut self) {
        self.game.state.phase = Phase::InfoCheck;
        if self.game.pool.entries().next().is_none() {
            self.finish(false, false, "error");
            return;
        }
        self.check_info(0);
    }

    fn check_info(&mut self, start: usize) {
        if let Some(seat) = (start..self.game.players.len()).find(|&i| !self.game.players[i].left) {
            if self
                .game
                .state
                .bond_choice
                .as_ref()
                .is_some_and(|b| b.picked.is_none())
            {
                self.request(seat, DecisionKind::BondGroup);
                return;
            }
            if !self.game.players[seat].info_ready {
                self.request(seat, DecisionKind::InfoReady);
                return;
            }
            self.check_info(seat + 1);
            return;
        }
        self.queue(0, FlowEvent::EndInfo);
    }

    fn pick_bond_group(&mut self, idx: usize) {
        let state = &mut self.game.state;
        let Some(choice) = state.bond_choice.as_mut().filter(|c| c.picked.is_none()) else {
            return;
        };
        let mut disabled = state.disabled_bonds.clone();
        disabled.extend(choice.groups[1 - idx].iter().cloned());
        choice.picked = Some(idx);
        self.game.set_disabled_bonds(disabled);
    }

    fn enter_band_draft(&mut self) {
        self.game.state.phase = Phase::BandDraft;
        let seats: Vec<_> = (0..self.game.players.len()).collect();
        let order = self.draw_order(&seats);
        let skips = if self.game.state.is_solo {
            0
        } else {
            int(&self.game.gd.band_draft()["skipsPerPlayer"]).unwrap_or(0)
        };
        let skips_left: serde_json::Map<_, _> =
            order.iter().map(|id| (id.clone(), json!(skips))).collect();
        self.game.state.draft = json!({"order":order,"idx":0,"picks":{} ,"skipsLeft":skips_left});
        self.start_draft_turn();
    }

    pub(crate) fn draw_order(&mut self, seats: &[usize]) -> Vec<String> {
        let mut order = seats.to_vec();
        if !self.game.state.is_solo {
            shuffle(&mut self.game.rng.draft, &mut order);
        }
        order
            .into_iter()
            .map(|seat| self.game.players[seat].player_id.clone())
            .collect()
    }

    pub(crate) fn draft_turn(&self) -> Option<usize> {
        let draft = &self.game.state.draft;
        let idx = draft["idx"].as_u64()? as usize;
        self.player_index(draft["order"][idx].as_str()?)
    }

    fn start_draft_turn(&mut self) {
        let idx = self.game.state.draft["idx"].as_u64().unwrap_or(0) as usize;
        let order = array(&self.game.state.draft["order"]);
        let next = (idx..order.len())
            .find(|&i| self.game.state.draft["picks"][order[i].as_str().unwrap()].is_null())
            .unwrap_or(order.len());
        self.game.state.draft["idx"] = json!(next);
        let Some(seat) = self.draft_turn() else {
            self.queue(0, FlowEvent::EndBand);
            return;
        };
        self.request(seat, DecisionKind::Band);
    }

    fn apply_band(&mut self, seat: usize, band: &str) {
        let ps = &mut self.game.players[seat];
        self.game.state.draft["picks"][&ps.player_id] = json!(band);
        ps.band_id = Some(band.into());
        if ps.alive {
            ps.lp = f64::from(self.game.gd.start_lp(band));
        }
        self.start_draft_turn();
    }

    fn skip_band(&mut self, seat: usize) -> Result<(), String> {
        if !self.game.can_skip_band(seat) {
            return Err("band turn cannot be skipped".into());
        }
        let draft = &mut self.game.state.draft;
        let ps = &self.game.players[seat];
        let skips = int(&draft["skipsLeft"][&ps.player_id]).unwrap();
        let idx = draft["idx"].as_u64().unwrap() as usize;
        let order = draft["order"].as_array_mut().unwrap();
        let id = order.remove(idx);
        order.push(id);
        draft["skipsLeft"][&ps.player_id] = json!(skips - 1);
        self.start_draft_turn();
        Ok(())
    }

    fn finish_band_draft(&mut self) {
        if self.game.gd.diy_bring_limits().is_some() {
            self.game.state.phase = Phase::CustomCheck;
            self.queue_next_diy(0);
        } else {
            self.enter_battle_check();
        }
    }

    fn queue_next_diy(&mut self, from: usize) {
        if let Some(seat) = (from..self.game.players.len())
            .find(|&i| !self.game.players[i].left && self.game.players[i].diy_bring.is_none())
        {
            self.queue(0, FlowEvent::DiyTurn(seat));
        } else {
            self.queue(0, FlowEvent::EndCustom);
        }
    }

    fn confirm_diy_bring(&mut self, seat: usize, slots: Vec<String>) -> Result<(), String> {
        let gd = &self.game.gd;
        let limits = gd.diy_bring_limits().ok_or("DIY bring disabled")?;
        let mut counts = std::collections::BTreeMap::new();
        let mut unique = std::collections::BTreeSet::new();
        for id in &slots {
            let tier = gd.tier_of(id);
            let n = counts.entry(tier).or_insert(0);
            *n += 1;
            if !unique.insert(id)
                || !self.game.can_bring_diy(seat, id)
                || *n > *limits.get(&tier).unwrap_or(&0)
            {
                return Err("unavailable DIY slot".into());
            }
        }
        let off = self.game.state.inactive_bond_set();
        let ps = &mut self.game.players[seat];
        ps.diy_bring = Some(slots);
        ps.init_diy_stock(gd, &off);
        Ok(())
    }

    fn enter_battle_check(&mut self) {
        self.game.state.phase = Phase::BattleCheck;
        let delay = (self.game.gd.timer("battleCheck") * 1000.).round() as u32;
        self.queue(delay, FlowEvent::StartRound);
    }

    pub(crate) fn start_round(&mut self, round: i32) {
        let m = &mut self.game;
        m.state.phase = Phase::RoundStart;
        m.state.round = round;
        m.fields.clear();
        m.state.unite_plan = Value::Null;
        m.state.unite_result_view = Value::Null;
        m.state.sp = Value::Null;
        m.state.wave = Value::Null.into();
        m.state.boss_waves = Value::Null.into();
        m.state.boss_pairs_round = None;
        if m.gd.is_leader_round(round) {
            self.plan_boss_waves();
        } else {
            let m = &mut self.game;
            let factions = if m.wave_setup.is_null() {
                json!(m.state.factions).into()
            } else {
                m.wave_setup.clone()
            };
            m.state.wave = build_normal_wave(&m.gd, &mut m.rng.waves, &factions, round).into();
        }
        let alive = self.alive_seats();
        self.game.start_round_seats(&alive);
        self.queue(ROUND_START, FlowEvent::AfterRoundStart);
    }

    pub(crate) fn after_round_start(&mut self) {
        if self.game.gd.sp_rounds().contains(&self.game.state.round) {
            self.enter_sp_draft();
        } else {
            self.enter_prep();
        }
    }
}

impl Match {
    pub(crate) fn band_taken(&self, seat: usize, band: &str) -> bool {
        crate::entries(&self.state.draft["picks"])
            .any(|(id, value)| id != &self.players[seat].player_id && value == band)
    }

    pub(crate) fn can_skip_band(&self, seat: usize) -> bool {
        let Some(ps) = self.players.get(seat) else {
            return false;
        };
        let draft = &self.state.draft;
        let Some(index) = draft["idx"].as_u64().and_then(|n| usize::try_from(n).ok()) else {
            return false;
        };
        let order = array(&draft["order"]);
        !self.state.is_solo
            && order.get(index).is_some_and(|id| *id == ps.player_id)
            && index + 1 < order.len()
            && int(&draft["skipsLeft"][&ps.player_id]).is_some_and(|n| n > 0)
    }

    /// Per-slot eligibility only. The combined pick must fit the per-tier limits.
    pub(crate) fn can_bring_diy(&self, seat: usize, id: &str) -> bool {
        let Some(ps) = self.players.get(seat) else {
            return false;
        };
        ps.diy_records.contains_key(id)
            && ps.diy.contains_key(id)
            && !ps.diy_banned.iter().any(|x| x == id)
            && self
                .gd
                .diy_bring_limits()
                .is_some_and(|limits| limits.get(&self.gd.tier_of(id)).is_some_and(|&n| n > 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gamedata::GameData, match_state::MatchOptions};
    use std::sync::Arc;

    use crate::player_state::Seat;

    fn data(mode: &str) -> Arc<GameData> {
        Arc::new(GameData::new(
            Arc::new(json!({
                "chess":{"test":{"tier":1,"visible":true}},
                "bands": {"a":{"sortId":1},"b":{"sortId":2},"c":{"sortId":3},"d":{"sortId":4}}
            })),
            mode,
        ))
    }

    fn seat(i: usize) -> Seat {
        Seat::from_account(i, &json!({})).unwrap()
    }

    fn game(n: usize) -> Match {
        Match::new(
            data("test"),
            MatchOptions::default(),
            (0..n).map(seat).collect(),
        )
        .unwrap()
    }

    fn decision(flow: &mut Flow, kind: DecisionKind) -> Decision {
        let Boundary::Decision(d) = flow.advance().unwrap() else {
            panic!("expected {kind:?}");
        };
        assert_eq!(d.kind, kind);
        d
    }

    #[test]
    fn leader_battles_count_like_ordinary_rounds_and_need_a_win_to_be_perfect() {
        use crate::fields::FieldSettlement;
        // Leader HP left, leaked enemies, whether the battle is perfect.
        for (hp, leaked, perfect) in [
            (0, json!([]), true),
            (0, json!([{}]), false),
            (1, json!([]), false),
        ] {
            let mut g = game(1);
            g.state.boss_pool = json!({"hp":hp});
            let id = g.players[0].player_id.clone();
            let leaks = array(&leaked).len() as f64;
            g.settle_final(&[FieldSettlement::new(
                json!({"perPlayer":{(id.as_str()):{
                    "perfect":true,"leaked":leaked,"killed":3,"damageDealt":40,"healingDone":7
                }}})
                .into(),
                [id.as_str()].into_iter(),
            )]);
            let stats = &g.players[0].stats;
            for (key, expected) in [
                ("perfectRounds", f64::from(u8::from(perfect))),
                ("leaks", leaks),
                ("kills", 3.),
                ("dmgDealt", 40.),
                ("healing", 7.),
            ] {
                assert_eq!(crate::number(&stats[key]), expected, "{key}");
            }
        }
    }

    #[test]
    fn decisions_pause_the_clock_and_reject_stale_replies() {
        let mut flow = Flow::new(game(1)).unwrap();
        let Boundary::Decision(info) = flow.advance().unwrap() else {
            panic!("expected explicit seat confirmation");
        };
        assert_eq!(info.kind, DecisionKind::InfoReady);
        flow.step(info.id, &json!(["infoReady"])).unwrap();
        let Boundary::Decision(decision) = flow.advance().unwrap() else {
            panic!("expected band draft")
        };
        let now = flow.game.state.elapsed_ms;
        assert_eq!(decision.kind, DecisionKind::Band);
        assert!(
            flow.step(decision.id + 1, &json!(["pickBand", "a"]))
                .is_err()
        );
        assert!(
            flow.step(decision.id, &json!(["pickBand", "unavailable"]))
                .is_err()
        );
        assert!(matches!(flow.advance().unwrap(),Boundary::Decision(d) if d == decision));
        assert_eq!(flow.game.state.elapsed_ms, now);
    }

    #[test]
    fn each_seat_chooses_its_own_band_and_clones_fork_at_the_same_turn() {
        let mut flow = Flow::new(game(4)).unwrap();
        for seat in 0..4 {
            let d = decision(&mut flow, DecisionKind::InfoReady);
            assert_eq!(d.seat, seat);
            flow.step(d.id, &json!(["infoReady"])).unwrap();
        }
        let first = decision(&mut flow, DecisionKind::Band);
        let mut fork = flow.clone();
        fork.step(first.id, &json!(["skipBand"])).unwrap();
        assert_ne!(decision(&mut fork, DecisionKind::Band).seat, first.seat);
        assert_eq!(decision(&mut flow, DecisionKind::Band), first);
        let mut seen = std::collections::BTreeSet::new();
        for band in ["a", "b", "c", "d"] {
            let d = decision(&mut flow, DecisionKind::Band);
            assert!(seen.insert(d.seat));
            if band != "a" {
                assert!(flow.step(d.id, &json!(["pickBand", "a"])).is_err());
            }
            flow.step(d.id, &json!(["pickBand", band])).unwrap();
            assert_eq!(flow.game.players[d.seat].band_id.as_deref(), Some(band));
        }
        assert!(fork.game.players.iter().all(|p| p.band_id.is_none()));
    }

    #[test]
    fn seat_and_account_mistakes_are_errors() {
        let start = |players| Match::new(data("test"), MatchOptions::default(), players);
        assert!(start(vec![]).is_err());
        assert!(start(vec![seat(1)]).is_err());
        assert!(start(vec![seat(0), seat(0)]).is_err());
        let duplicate = Seat {
            player_id: "p0".into(),
            ..seat(1)
        };
        assert!(start(vec![seat(0), duplicate]).is_err());
        assert!(
            Match::new(
                data("mode_single_20"),
                MatchOptions::default(),
                vec![seat(0), seat(1)]
            )
            .is_err()
        );
        for invalid in [
            json!({"seat":1}),
            json!({"playerId":"other"}),
            json!({"ops":null}),
            json!({"roster":{}}),
            json!([]),
        ] {
            assert!(Seat::from_account(0, &invalid).is_err());
        }
        for invalid in [
            json!({"ops":{"missing":{"potential":7}}}),
            json!({"diy":{"unknown":{"charId":"unknown"}}}),
            json!({"loadout":{"test":{"skil":1}}}),
        ] {
            assert!(start(vec![Seat::from_account(0, &invalid).unwrap()]).is_err());
        }
    }

    #[test]
    fn a_failed_battle_cannot_be_a_normal_result() {
        let mut flow = Flow::new(game(1)).unwrap();
        let _ = decision(&mut flow, DecisionKind::InfoReady);
        flow.game.state.sim_errors = 1;
        assert!(flow.advance().unwrap_err().contains("1 battle errors"));
    }

    #[test]
    fn clones_of_an_arranged_board_keep_independent_prep_decisions() {
        let mut m = game(1);
        m.state.round = 1;
        m.players[0].deploy_cap_min = 2;
        let piece = m
            .state
            .new_piece(crate::player_state::PieceKind::Chess, "test");
        let uid = piece.uid;
        m.players[0].board.push(("10,4".into(), piece));
        let wave = build_normal_wave(&m.gd, &mut simcore_model::rng::Rng(1), &Value::Null, 1);
        m.state.phase = Phase::Prep;
        m.state.wave = wave.into();
        let mut source = Flow::resume(m);
        source.request(0, DecisionKind::Prep);
        let layout = json!({"pieces":[{"uid":uid,"row":10,"col":4,"dir":"DOWN"}],"summons":[]});
        let arranged = source.clone().arranged(layout.clone()).unwrap();
        let mut first = arranged.clone();
        let d = decision(&mut first, DecisionKind::Prep);
        first.step(d.id, &json!(["end"])).unwrap();
        let mut second = arranged;
        assert!(!second.game.players[0].ready);
        assert_eq!(second.game.players[0].board[0].1.dir(), "DOWN");
        assert_eq!(decision(&mut second, DecisionKind::Prep), d);
        assert!(second.arranged(layout).is_err());
        assert_ne!(source.game.players[0].board[0].1.dir(), "DOWN");
    }

    #[test]
    fn a_required_choice_blocks_ready_and_board_actions_until_explicitly_picked() {
        let mut m = game(1);
        m.state.phase = Phase::Prep;
        let empty = json!({"pieces":[],"summons":[]});
        assert!(m.plan_layout(0, &empty).unwrap().is_empty());
        m.players[0].command_drafts.push(json!({"id":"command"}));
        assert!(m.step_preparation(0, &json!(["end"])).is_err());
        assert!(m.step_preparation(0, &json!(["freeze"])).is_err());
        assert!(m.plan_layout(0, &empty).is_err());
        m.players[0].command_drafts.clear();
        // A reward is no such choice: it only closes the shop's goods.
        m.players[0].offers.push(json!({"due":0}));
        assert!(m.step_preparation(0, &json!(["freeze"])).is_err());
        assert!(m.plan_layout(0, &empty).is_ok());
        m.step_preparation(0, &json!(["end"])).unwrap();
        assert!(m.players[0].ready);
        m.end_player_prep(0);
        assert!(m.players[0].offers.is_empty());
        assert!(m.plan_layout(0, &empty).is_err());
    }

    #[test]
    fn a_layout_must_be_complete_typed_and_unambiguous_even_when_empty() {
        let mut m = game(1);
        let empty = json!({"pieces":[],"summons":[]});
        assert!(m.plan_layout(0, &empty).is_err());
        m.state.phase = Phase::Prep;
        assert!(m.plan_layout(1, &empty).is_err());
        for invalid in [
            json!([[], []]),
            json!({"pieces":[]}),
            json!({"pieces":[],"summons":[],"extra":0}),
            json!({"pieces":[[1,9,2,"RIGHT"]],"summons":[]}),
            json!({"pieces":[{"uid":1,"row":9,"col":2}],"summons":[]}),
            json!({"pieces":[],"summons":[{"owner":1,"token":"t","row":9,"col":2,"dir":"EAST"}]}),
        ] {
            assert!(m.plan_layout(0, &invalid).is_err());
        }
        let colliding = [(1, (9, 2), "RIGHT")];
        let summon = [(1, "t".into(), (9, 2), "UP")];
        assert!(
            m.plan_moves_to(0, &colliding, &summon)
                .unwrap_err()
                .contains("tile")
        );
        assert!(
            m.plan_moves_to(0, &[(1, (-1, 2), "UP")], &[])
                .unwrap_err()
                .contains("tile")
        );
    }
}
