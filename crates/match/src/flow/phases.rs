use super::common::{BAND_TURN_SECONDS, ROUND_START};
use crate::{
    array, int,
    match_state::{Match, MatchEvent, Phase},
    pool::{SharedPool, banned_chess_for_bonds},
    shuffle, truthy,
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
pub enum FlowEvent {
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

#[derive(Clone)]
pub struct Flow {
    pub game: Match,
    pub(crate) decision: Option<Decision>,
    decision_seq: u64,
    pub(crate) specs: Vec<simcore::field::FieldInput>,
    pub(crate) battle_pending: bool,
    pub(crate) unite_result: crate::fields::BattleResult,
    pub(crate) result: Value,
}

impl Flow {
    pub fn new(game: Match) -> Result<Self, String> {
        if game.state.phase != Phase::Lobby
            || !game.clock.instant
            || !(1..=4).contains(&game.players.len())
        {
            return Err("flow needs a new virtual match with 1–4 seats".into());
        }
        Ok(Self {
            game,
            decision: None,
            decision_seq: 0,
            specs: Vec::new(),
            battle_pending: false,
            unite_result: Default::default(),
            result: Value::Null,
        })
    }

    pub fn advance(&mut self) -> Result<Boundary<'_>, String> {
        if self.game.state.phase == Phase::Lobby {
            self.enter_info_check();
        }
        while self.decision.is_none() && !self.battle_pending && !self.game.state.ended {
            let event = self
                .game
                .next_event()
                .ok_or("match stopped before a decision or result")?;
            self.advance_event(event)?;
        }
        Ok(if let Some(request) = self.decision {
            Boundary::Decision(request)
        } else if self.battle_pending {
            Boundary::Battle(&self.specs)
        } else {
            Boundary::Result(&self.result)
        })
    }

    pub fn step(&mut self, id: u64, action: &Value) -> Result<(), String> {
        let d = self
            .decision
            .filter(|d| d.id == id)
            .ok_or("stale match decision")?;
        let cmd = action[0].as_str().ok_or("expected an action array")?;
        match (d.kind, cmd) {
            (DecisionKind::BondGroup, "pickBondGroup") => {
                let idx = action[1]
                    .as_u64()
                    .filter(|&n| n <= 1)
                    .ok_or("invalid bond group")?;
                self.pick_bond_group(idx as usize);
                self.check_info(d.seat);
            }
            (DecisionKind::InfoReady, "infoReady") => {
                self.game.players[d.seat].info_ready = true;
                self.check_info(d.seat + 1);
            }
            (DecisionKind::Band, "pickBand") => {
                let band = action[1].as_str().ok_or("invalid band")?;
                if !self.game.gd.band_allowed(band) || self.band_taken(d.seat, band) {
                    return Err("unavailable band".into());
                }
                self.apply_band(d.seat, band);
            }
            (DecisionKind::Band, "skipBand") => self.skip_band(d.seat)?,
            (DecisionKind::DiyBring, "pickDiy" | "diyBring") => {
                let slots: Vec<String> = serde_json::from_value(action[1].clone())
                    .map_err(|_| "expected DIY slot list")?;
                self.confirm_diy_bring(d.seat, slots)?;
                self.queue_next_diy(d.seat + 1);
            }
            (DecisionKind::Card, "pickCard") => {
                self.game
                    .step_preparation(d.seat, action)
                    .map_err(|e| e.0)?;
                self.request_human_card();
            }
            (DecisionKind::Prep, "end") => self.game.set_ready(d.seat, true).map_err(|e| e.0)?,
            (DecisionKind::Prep, _) => {
                self.game
                    .step_preparation(d.seat, action)
                    .map_err(|e| e.0)?;
            }
            _ => return Err("action does not match decision".into()),
        }
        if self.decision == Some(d) {
            self.decision = None;
        }
        if d.kind == DecisionKind::Prep && !self.game.players[d.seat].ready {
            self.request(d.seat, DecisionKind::Prep);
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
        self.game.later(
            self.game.state.scaled(f64::from(ms)),
            MatchEvent::Flow(event),
        );
    }

    fn advance_event(&mut self, event: MatchEvent) -> Result<(), String> {
        match event {
            MatchEvent::Flow(FlowEvent::EndInfo) => self.enter_band_draft(),
            MatchEvent::Flow(FlowEvent::EndBand) => self.finish_band_draft(),
            MatchEvent::Flow(FlowEvent::DiyTurn(seat)) => {
                self.request(seat, DecisionKind::DiyBring)
            }
            MatchEvent::Flow(FlowEvent::EndCustom) => self.enter_battle_check(),
            MatchEvent::Flow(FlowEvent::PrepTurn { seat, round }) => self.prep_turn(seat, round),
            MatchEvent::Flow(FlowEvent::RunFields) => self.battle_pending = true,
            MatchEvent::Flow(FlowEvent::AfterCombat) => self.after_combat()?,
            MatchEvent::Flow(FlowEvent::FinishUnite) => self.finish_unite()?,
            MatchEvent::Flow(FlowEvent::AfterBoss {
                hidden,
                victory,
                eligible,
            }) => self.after_boss(hidden, victory, eligible),
            MatchEvent::PhaseDeadline => match self.game.state.phase {
                Phase::BattleCheck => self.start_round(1),
                Phase::RoundStart => self.after_round_start(),
                Phase::Settle => self.after_settle(),
                phase => return Err(format!("unexpected deadline in {phase:?}")),
            },
            MatchEvent::FinishSpDraft => self.finish_sp_draft(),
            MatchEvent::PrepReady => {
                self.game
                    .state
                    .deferred
                    .insert("_prepEndQueued".into(), json!(false));
                if self.game.state.phase == Phase::Prep
                    && self.game.alive_players().all(|p| p.ready)
                {
                    self.end_prep()?;
                }
            }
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
        if !self.game.solo_untimed() {
            self.game
                .set_deadline(Some(self.game.gd.timer("infoCheck")), false);
        }
        self.game.set_deadline(None, false);
        self.queue(0, FlowEvent::EndInfo);
    }

    fn pick_bond_group(&mut self, idx: usize) {
        let state = &mut self.game.state;
        let Some(choice) = state.bond_choice.as_mut().filter(|c| c.picked.is_none()) else {
            return;
        };
        state
            .disabled_bonds
            .extend(choice.groups[1 - idx].iter().cloned());
        state.disabled_bonds.sort();
        state.banned_chess = banned_chess_for_bonds(
            &self.game.gd,
            &state.disabled_bonds,
            &state.static_inactive_bonds,
        );
        self.game.pool = SharedPool::new(self.game.gd.clone(), &state.banned_chess);
        choice.picked = Some(idx);
        let off = state
            .disabled_bonds
            .iter()
            .chain(&state.static_inactive_bonds)
            .map(String::as_str)
            .collect();
        for ps in &mut self.game.players {
            ps.init_diy_stock(&self.game.gd, &off);
        }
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
        self.game.state.draft = json!({"order":order,"idx":0,"picks":{},"skipsLeft":skips_left,
            "untimed":self.game.solo_untimed(),"turnDeadline":0,"focus":[]});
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
        self.game.set_deadline(None, false);
        let idx = self.game.state.draft["idx"].as_u64().unwrap_or(0) as usize;
        let order = array(&self.game.state.draft["order"]);
        let next = (idx..order.len())
            .find(|&i| self.game.state.draft["picks"][order[i].as_str().unwrap()].is_null())
            .unwrap_or(order.len());
        self.game.state.draft["idx"] = json!(next);
        let Some(seat) = self.draft_turn() else {
            self.game.state.draft["turnDeadline"] = json!(0);
            self.queue(0, FlowEvent::EndBand);
            return;
        };
        if !truthy(&self.game.state.draft["untimed"]) {
            self.game
                .set_deadline(Some(f64::from(BAND_TURN_SECONDS)), false);
            self.game.state.draft["turnDeadline"] = json!(self.game.state.deadline);
        }
        self.request(seat, DecisionKind::Band);
    }

    pub fn band_taken(&self, seat: usize, band: &str) -> bool {
        crate::entries(&self.game.state.draft["picks"])
            .any(|(id, value)| id != &self.game.players[seat].player_id && value == band)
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

    pub(crate) fn can_skip_band(&self, seat: usize) -> bool {
        let draft = &self.game.state.draft;
        !self.game.state.is_solo
            && int(&draft["skipsLeft"][&self.game.players[seat].player_id]).unwrap_or(0) > 0
            && array(&draft["order"]).len() > draft["idx"].as_u64().unwrap_or(0) as usize + 1
    }
    fn skip_band(&mut self, seat: usize) -> Result<(), String> {
        if !self.can_skip_band(seat) {
            return Err("band turn cannot be skipped".into());
        }
        let draft = &mut self.game.state.draft;
        let ps = &self.game.players[seat];
        let skips = int(&draft["skipsLeft"][&ps.player_id]).unwrap();
        let idx = draft["idx"].as_u64().unwrap_or(0) as usize;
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
            if !self.game.solo_untimed() {
                self.game
                    .set_deadline(Some(self.game.gd.custom_check_seconds()), false);
            }
            self.game.set_deadline(None, false);
            self.queue(0, FlowEvent::EndCustom);
        }
    }

    pub(crate) fn check_diy_bring(&self, seat: usize, slots: &[&String]) -> Result<(), String> {
        let ps = &self.game.players[seat];
        let gd = &self.game.gd;
        let limits = gd.diy_bring_limits().ok_or("DIY bring disabled")?;
        let mut counts = std::collections::BTreeMap::new();
        let mut unique = std::collections::BTreeSet::new();
        for &id in slots {
            let tier = gd.tier_of(id);
            let n = counts.entry(tier).or_insert(0);
            *n += 1;
            if !ps.diy.contains_key(id)
                || ps.diy_banned.contains(id)
                || !unique.insert(id)
                || *n > *limits.get(&tier).unwrap_or(&0)
            {
                return Err("unavailable DIY slot".into());
            }
        }
        Ok(())
    }

    fn confirm_diy_bring(&mut self, seat: usize, slots: Vec<String>) -> Result<(), String> {
        self.check_diy_bring(seat, &slots.iter().collect::<Vec<_>>())?;
        let gd = &self.game.gd;
        let state = &self.game.state;
        let off = state
            .disabled_bonds
            .iter()
            .chain(&state.static_inactive_bonds)
            .map(String::as_str)
            .collect();
        let ps = &mut self.game.players[seat];
        ps.diy_bring = Some(slots);
        ps.init_diy_stock(gd, &off);
        Ok(())
    }

    fn enter_battle_check(&mut self) {
        self.game.state.phase = Phase::BattleCheck;
        self.game.set_deadline(
            Some(self.game.gd.timer("battleCheck")),
            self.game.solo_untimed(),
        );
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
        if round == m.gd.boss_round() || Some(round) == m.gd.hidden_round() {
            self.plan_boss_waves();
        } else {
            let m = &mut self.game;
            let factions = if m.wave_setup.is_null() {
                json!(m.state.factions)
            } else {
                m.wave_setup.clone()
            };
            m.state.wave =
                json!(build_normal_wave(&m.gd, &mut m.rng.waves, &factions, round)).into();
        }
        let alive = self.alive_seats();
        let m = &mut self.game;
        for &seat in &alive {
            m.start_player_round(seat, round);
        }
        for &seat in &alive {
            m.emit_effect(seat, "onRoundStart", json!({"round":round}));
        }
        for seat in 0..m.players.len() {
            if !m.players[seat].alive {
                m.dispatch_eliminated(seat, "onRoundStart", json!({"round":round}));
            }
        }
        for &seat in &alive {
            m.recompute_player(seat);
        }
        m.set_deadline(Some(f64::from(ROUND_START) / 1000.), m.solo_untimed());
    }

    fn after_round_start(&mut self) {
        if self.game.gd.sp_rounds().contains(&self.game.state.round) {
            self.enter_sp_draft();
        } else {
            self.enter_prep();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{gamedata::GameData, match_state::MatchOptions};
    use std::sync::Arc;

    #[test]
    fn decisions_pause_the_clock_and_reject_stale_replies() {
        let gd = Arc::new(GameData::new(
            Arc::new(json!({
                "chess":{"test":{"tier":1,"visible":true}},
                "bands":{"test":{"id":"test","sortId":1}}
            })),
            "test",
        ));
        let seat = serde_json::from_value(json!({"playerId":"p","seat":0})).unwrap();
        let mut flow =
            Flow::new(Match::new(gd, MatchOptions::default(), vec![seat]).unwrap()).unwrap();
        let Boundary::Decision(decision) = flow.advance().unwrap() else {
            panic!("expected band draft")
        };
        assert_eq!(decision.kind, DecisionKind::InfoReady);
        flow.step(decision.id, &json!(["infoReady"])).unwrap();
        let Boundary::Decision(decision) = flow.advance().unwrap() else {
            panic!("expected band")
        };
        let now = flow.game.clock.now();
        assert_eq!(decision.kind, DecisionKind::Band);
        assert!(
            flow.step(decision.id + 1, &json!(["pickBand", "test"]))
                .is_err()
        );
        assert!(
            flow.step(decision.id, &json!(["pickBand", "unavailable"]))
                .is_err()
        );
        assert!(matches!(flow.advance().unwrap(),Boundary::Decision(d) if d == decision));
        assert_eq!(flow.game.clock.now(), now);
    }
}
