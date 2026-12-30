use super::{
    common::COMBAT_END,
    phases::{Flow, FlowEvent},
};
use crate::{
    fields::{FieldSettlement, empty_per_player},
    match_state::{Match, Phase},
    number,
    waves::{Wave, with_bounties},
};
use serde::Deserialize;
use serde_json::{Value, json};
use simcore::field::FieldInput;
use simcore_model::{rng::derive, wave_content::Frame};

pub(super) struct Opening<'a> {
    pub kind: &'static str,
    pub round: i32,
    pub wave: &'a Wave,
    pub side: Option<&'a str>,
}

impl Match {
    pub(super) fn sanitize_spawns(
        &self,
        mut spawns: Vec<Value>,
        owner: Option<&str>,
    ) -> Vec<Value> {
        spawns.retain_mut(|s| {
            if s["enemyKey"]
                .as_str()
                .and_then(|key| self.gd.enemy(key))
                .is_none()
            {
                return false;
            }
            if !s["mods"].is_object() {
                s["mods"] = json!({});
            }
            if let Some(owner) = owner.filter(|_| s["ownerPlayerId"].is_null()) {
                s["ownerPlayerId"] = json!(owner);
            }
            let coins = number(&s["bounty"]["coins"]).trunc();
            if coins > 0. && s["mods"]["bountyId"].is_null() && s["mods"]["bountyCoins"].is_null() {
                s["mods"]["bountyCoins"] = json!(coins);
            }
            true
        });
        spawns
    }

    // Effects change the input and spawns in place.
    pub(super) fn open_field(
        &mut self,
        seat: usize,
        input: Value,
        spawns: Vec<Value>,
        opening: Opening<'_>,
    ) -> (Value, Vec<Value>) {
        let mut event =
            json!({"input":null,"kind":opening.kind,"round":opening.round,"spawns":null});
        event["input"] = input;
        event["spawns"] = Value::Array(spawns);
        if crate::ducklord::duck_for_round(self, seat).is_some() {
            event["waveSpawns"] = Value::Array(opening.wave.spawns.clone());
            event["routes"] = Value::Array(opening.wave.routes.clone());
        }
        if opening.kind != "normal" {
            event["side"] = json!(opening.side);
        }
        let mut event = self.emit_effect(seat, "onBattleStart", event);
        let input = event.get_mut("input").map(Value::take).unwrap_or_default();
        let spawns = event.get_mut("spawns").map(Value::take).unwrap_or_default();
        let Value::Array(spawns) = spawns else {
            unreachable!("built-in spawns must be an array")
        };
        (input, spawns)
    }

    pub(crate) fn battle_header(&self, mut opts: Value) -> Value {
        let mut spec = json!({
            "v":1,"battleId":null,"fieldId":null,"kind":"normal","seed":1,"modeId":self.state.mode_id,
            "round":self.state.round,"stageId":self.state.stage_id,"rect":null,"timeLimit":null,
            "players":[],"spawns":[],"routes":[],"flags":{},"enemyOverrides":{},"waveId":null,
            "bossId":null,"content":"full","boss":null
        });
        spec.as_object_mut()
            .unwrap()
            .append(opts.as_object_mut().unwrap());
        if spec["seed"] == 0 {
            spec["seed"] = json!(1);
        }
        if let Some(version) = self.gd.config()["version"]["id"].as_str() {
            spec["version"] = json!(version);
        }
        spec
    }

    pub(crate) fn field(
        &self,
        header: Value,
        seed: u32,
        mut players: Vec<Value>,
        spawns: Vec<Value>,
    ) -> FieldInput {
        for player in &mut players {
            Self::normalize_battle_player(player);
        }
        FieldInput::new(header.into(), seed.max(1), players.into(), spawns.into())
    }

    fn normalize_battle_player(p: &mut Value) {
        for u in p["units"].as_array_mut().into_iter().flatten() {
            if u["moduleId"].is_null() {
                u.as_object_mut().unwrap().shift_remove("moduleId");
            }
            if u["skillIndex"].is_null() {
                u.as_object_mut().unwrap().shift_remove("skillIndex");
            }
            if let Some(diy) = u.get_mut("diy").and_then(Value::as_object_mut) {
                diy.retain(|_, v| !v.is_null());
            }
        }
    }

    pub fn normal_opts(&mut self, seat: usize) -> Result<FieldInput, String> {
        let wave = self
            .state
            .wave
            .parsed(0)
            .cloned()
            .map_err(|e| format!("normal wave: {e}"))?;
        let ps = &self.players[seat];
        let owner = ps.player_id.clone();
        let mut spawns = with_bounties(
            &self.gd,
            self.state.round,
            &wave,
            &[(&ps.bounties, &owner)],
        );
        for s in &mut spawns {
            s["ownerPlayerId"] = json!(owner);
        }
        let input = self.battle_input(seat, "L", 0, &Default::default(), false);
        let seed = self.normal_seed(self.state.seed, seat);
        let (player, spawns) = self.open_field(
            seat,
            input,
            spawns,
            Opening {
                kind: "normal",
                round: self.state.round,
                wave: &wave,
                side: None,
            },
        );
        let field = self.normal_header(&wave, format!("n:{owner}"), seed);
        Ok(self.field(
            field,
            seed,
            vec![player],
            self.sanitize_spawns(spawns, Some(&owner)),
        ))
    }

    fn normal_seed(&self, seed: u32, seat: usize) -> u32 {
        derive(
            seed,
            &format!("n:{}:{}", self.state.round, self.players[seat].seat),
        )
    }

    fn normal_header(&self, wave: &Wave, field_id: String, seed: u32) -> Value {
        let mut flags = self.gd.fight_flags(self.state.round, Frame::FIELD);
        flags["layerGainsEnabled"] = json!(true);
        self.battle_header(json!({
            "seed":seed,"fieldId":field_id,"rect":{"r0":9,"r1":12,"c0":0,"c1":10},
            "timeLimit":wave.time_limit,"routes":wave.routes,"flags":flags,"enemyOverrides":wave.overrides,"waveId":wave.template_id
        }))
    }

    pub fn finish_combat(&mut self, results: &[FieldSettlement]) {
        for res in results {
            self.state.sim_errors += res.result.errors();
            for (id, pp) in res.ordered_seats() {
                self.finish_seat(id.to_owned(), pp.clone());
            }
        }
    }

    fn finish_seat(&mut self, id: String, mut pp: Value) {
        if pp.is_null() {
            pp = empty_per_player();
        }
        for field in ["layerGains", "tempLayerGains"] {
            if let Some(obj) = pp.get_mut(field).and_then(Value::as_object_mut) {
                obj.retain(|bond, _| !self.gd.no_stack(bond));
            }
        }
        if let Some(seat) = self.players.iter().position(|p| p.player_id == id) {
            self.reconcile_command_chests(seat, &pp);
            if pp["layerGains"].as_object().is_some_and(|g| !g.is_empty()) {
                self.players[seat].pending_layer_gains =
                    Deserialize::deserialize(&pp["layerGains"]).ok();
            }
            if pp["tempLayerGains"]
                .as_object()
                .is_some_and(|g| !g.is_empty())
            {
                self.players[seat].pending_temp_layers =
                    Deserialize::deserialize(&pp["tempLayerGains"]).ok();
            }
        }
        self.state.last_results.push((id, pp));
    }
}

impl Flow {
    pub(crate) fn launch(&mut self, specs: Vec<FieldInput>) {
        self.game.fields = specs
            .iter()
            .map(|s| s.header()["fieldId"].as_str().unwrap().to_owned())
            .collect();
        self.specs = specs;
        self.queue(0, FlowEvent::RunFields);
    }

    pub(crate) fn start_combat(&mut self) -> Result<(), String> {
        self.game.state.phase = Phase::Combat;
        self.game.state.last_results.clear();
        let specs = self
            .alive_seats()
            .into_iter()
            .map(|seat| self.game.normal_opts(seat))
            .collect::<Result<Vec<_>, _>>()?;
        self.launch(specs);
        Ok(())
    }

    pub(crate) fn after_combat(&mut self) -> Result<(), String> {
        if let Some(plan) = crate::unite::plan_unite(&self.game, &self.game.state.last_results) {
            self.start_unite(plan);
        } else {
            self.settle_normal(None, None);
        }
        Ok(())
    }

    fn submit_battles(
        &mut self,
        results: &[FieldSettlement],
        boss: Option<&super::boss_rounds::BossResolution>,
    ) -> Result<(), String> {
        if !self.battle_pending
            || results.len() != self.specs.len()
            || results.iter().any(|r| !r.result.valid())
        {
            return Err("invalid results for pending fields".into());
        }
        match self.game.state.phase {
            Phase::Combat => {
                self.game.finish_combat(results);
                self.queue(COMBAT_END, FlowEvent::AfterCombat);
            }
            Phase::Unite => {
                self.unite_result = results[0].result.clone();
                self.game.state.sim_errors += results[0].result.errors();
                self.queue(COMBAT_END, FlowEvent::FinishUnite);
            }
            Phase::FinalAssault | Phase::HiddenCore => {
                let boss = boss.ok_or("missing boss resolution")?;
                self.finish_final(results, boss);
            }
            _ => return Err("unexpected field results".into()),
        }
        self.battle_pending = false;
        Ok(())
    }

    /// Fight every pending field to its end and settle it into the match.
    pub fn fight(&mut self, pack: &simcore::pack::Pack) -> Result<Vec<FieldSettlement>, String> {
        if !self.battle_pending {
            return Err("no pending fields".into());
        }
        let boss = matches!(
            self.game.state.phase,
            Phase::FinalAssault | Phase::HiddenCore
        );
        let runner = crate::fields::FieldRunner::new(pack, &self.specs, boss)?;
        let (results, resolution) = if boss {
            let (results, resolution) = self.run_boss(runner)?;
            (results, Some(resolution))
        } else {
            (runner.run_instant()?, None)
        };
        self.submit_battles(&results, resolution.as_ref())?;
        Ok(results)
    }
}
