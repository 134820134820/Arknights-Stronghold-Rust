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
use serde_json::{Value, json};
use simcore::field::FieldInput;
use simcore_model::rng::derive;

pub(crate) struct NormalBattleSetup {
    wave: std::sync::Arc<Wave>,
    spawns: Vec<Value>,
}

impl NormalBattleSetup {
    pub(crate) fn opening_event(&self, round: i32, input: &Value, preview: bool) -> Value {
        let mut event = json!({"input":input,"kind":"normal","round":round,"spawns":self.spawns,
            "waveSpawns":self.wave.spawns,"routes":self.wave.routes});
        if preview {
            event["preview"] = json!(true);
        }
        event
    }
}

impl Match {
    pub(crate) fn sanitize_spawns(&self, spawns: &[Value], owner: Option<&str>) -> Vec<Value> {
        spawns
            .iter()
            .filter_map(|s| {
                self.gd.enemy(s["enemyKey"].as_str()?)?;
                let mut s = s.clone();
                if !s["mods"].is_object() {
                    s["mods"] = json!({});
                }
                if let Some(owner) = owner.filter(|_| s["ownerPlayerId"].is_null()) {
                    s["ownerPlayerId"] = json!(owner);
                }
                let coins = number(&s["bounty"]["coins"]).trunc();
                if coins > 0.
                    && s["mods"]["bountyId"].is_null()
                    && s["mods"]["bountyCoins"].is_null()
                {
                    s["mods"]["bountyCoins"] = json!(coins);
                }
                Some(s)
            })
            .collect()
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
        if let Some(version) = self
            .state
            .version
            .as_deref()
            .or_else(|| self.gd.config()["version"]["id"].as_str())
            .filter(|&v| v != "act2autochess")
        {
            spec["version"] = json!(version);
        }
        if self.state.rules["morphPairing"] == "plus" {
            spec["morphPairing"] = json!("plus");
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
        FieldInput::native(header.into(), seed.max(1), players.into(), spawns.into())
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
        self.normal_opts_for(seat, false)
    }

    pub(crate) fn normal_opts_for(
        &mut self,
        seat: usize,
        preview: bool,
    ) -> Result<FieldInput, String> {
        let setup = self.normal_battle_setup(seat)?;
        let input = self.battle_input(seat, "L", 0, &Default::default(), false);
        let ps = &self.players[seat];
        let owner = ps.player_id.clone();
        let seed = self.normal_seed(self.state.seed, seat);
        let ev = setup.opening_event(self.state.round, &input, preview);
        let ev = self.emit_effect(seat, "onBattleStart", ev);
        let (player, spawns) = self.finish_opening(&setup, &input, &owner, ev);
        let prefix = if preview { "r" } else { "n" };
        let field = self.normal_header(&setup, format!("{prefix}:{owner}"), seed);
        Ok(FieldInput::native(
            field.into(),
            seed.max(1),
            vec![player].into(),
            spawns.into(),
        ))
    }

    pub(crate) fn normal_battle_setup(&self, seat: usize) -> Result<NormalBattleSetup, String> {
        let wave = self
            .state
            .wave
            .parsed(0)
            .cloned()
            .map_err(|e| format!("normal wave: {e}"))?;
        let ps = &self.players[seat];
        let owner = &ps.player_id;
        let mut spawns =
            with_bounties(&self.gd, self.state.round, &wave, &ps.bounties, owner, None);
        for s in &mut spawns {
            s["ownerPlayerId"] = json!(owner);
        }
        Ok(NormalBattleSetup { wave, spawns })
    }

    pub(crate) fn finish_opening(
        &self,
        setup: &NormalBattleSetup,
        input: &Value,
        owner: &str,
        mut ev: Value,
    ) -> (Value, Vec<Value>) {
        let mut player = if ev["input"].is_object() {
            ev["input"].take()
        } else {
            input.clone()
        };
        Self::normalize_battle_player(&mut player);
        (
            player,
            self.sanitize_spawns(
                ev["spawns"].as_array().unwrap_or(&setup.spawns),
                Some(owner),
            ),
        )
    }

    pub(crate) fn normal_seed(&self, seed: u32, seat: usize) -> u32 {
        derive(
            seed,
            &format!("n:{}:{}", self.state.round, self.players[seat].seat),
        )
    }

    pub(crate) fn normal_header(
        &self,
        setup: &NormalBattleSetup,
        field_id: String,
        seed: u32,
    ) -> Value {
        let wave = &setup.wave;
        let mut flags = self.gd.fight_flags(self.state.round);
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
                let mut pp = if pp.is_null() {
                    empty_per_player()
                } else {
                    pp.clone()
                };
                for field in ["layerGains", "tempLayerGains"] {
                    if let Some(obj) = pp[field].as_object() {
                        let filtered: serde_json::Map<_, _> = obj
                            .iter()
                            .filter(|(bond, _)| {
                                !self.gd.no_stack(bond) && !self.bond_disabled_in_draw(bond)
                            })
                            .map(|(bond, n)| (bond.clone(), n.clone()))
                            .collect();
                        pp[field] = Value::Object(filtered);
                    }
                }
                self.state.last_results.push((id.to_owned(), pp.clone()));
                if let Some(seat) = self.players.iter().position(|p| p.player_id == id) {
                    self.reconcile_command_chests(seat, &pp);
                    if let Some(gains) = pp["layerGains"].as_object().filter(|g| !g.is_empty()) {
                        self.players[seat].pending_layer_gains =
                            serde_json::from_value(json!(gains)).ok();
                    }
                    if let Some(temp) = pp["tempLayerGains"].as_object().filter(|g| !g.is_empty()) {
                        self.players[seat].pending_temp_layers =
                            serde_json::from_value(json!(temp)).ok();
                    }
                }
            }
        }
        self.state.deadline = 0.;
    }
}

impl Flow {
    pub(crate) fn launch(&mut self, specs: Vec<FieldInput>) {
        self.game.fields = specs
            .iter()
            .map(|s| s.header()["fieldId"].as_str().unwrap().to_owned())
            .collect();
        self.specs = specs;
        self.game.state.deadline = 0.; // instant scheduler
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

    pub fn submit_battles(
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

    pub fn fight(&mut self, pack: &simcore::pack::Pack) -> Result<Vec<FieldSettlement>, String> {
        let (results, resolution) = self.simulate_battles(pack)?;
        self.submit_battles(&results, resolution.as_ref())?;
        Ok(results)
    }

    pub fn simulate_battles(
        &self,
        pack: &simcore::pack::Pack,
    ) -> Result<
        (
            Vec<FieldSettlement>,
            Option<super::boss_rounds::BossResolution>,
        ),
        String,
    > {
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
            (runner.run_fields()?, None)
        };
        Ok((results, resolution))
    }
}
