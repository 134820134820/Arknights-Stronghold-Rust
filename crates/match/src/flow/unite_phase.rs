use super::phases::Flow;
use crate::{
    match_state::{Match, Phase},
    unite::{UnitePlan, unite_battle_opts},
};
use serde_json::json;
use simcore_model::rng::derive;

impl Match {
    pub fn unite_opts(&mut self, plan: &UnitePlan) -> simcore::field::FieldInput {
        let limit = self.gd.unite_time_limit(self.state.round);
        let (mut wave, players) = unite_battle_opts(
            self,
            plan,
            limit,
            |m, id, o| {
                let seat = m.players.iter().position(|p| p.player_id == id).unwrap();
                let mut input = m.battle_input(seat, o.side, o.col_offset, o.carry, o.reached);
                if let Some(marks) = input
                    .get_mut("commandMarks")
                    .and_then(|marks| marks.as_array_mut())
                    && let Some((_, normal)) = m.state.last_results.iter().find(|(p, _)| p == id)
                {
                    crate::band_commands::retain_surviving_chests(marks, normal);
                }
                input
            },
            |m, id, o| {
                let seat = m.players.iter().position(|p| p.player_id == id).unwrap();
                let mut event = m.emit_effect(
                    seat,
                    "onBattleStart",
                    json!({"input":o.input,
                    "kind":o.kind,"round":o.round,"spawns":o.spawns}),
                );
                if let Some(spawns) = event
                    .get_mut("spawns")
                    .and_then(serde_json::Value::as_array_mut)
                {
                    *o.spawns = std::mem::take(spawns);
                }
                event.get_mut("input").map(serde_json::Value::take)
            },
        );
        let seed = derive(self.state.seed, &format!("u:{}", self.state.round));
        let overrides = self.state.wave.parsed(0).map_or_else(|_| json!({}), |w| w.overrides.clone());
        let mut flags = self.gd.help_flags();
        flags["layerGainsEnabled"] = json!(false);
        let header = self.battle_header(json!({
            "fieldId":"u","kind":"unite","seed":seed,
            "rect":{"r0":9,"r1":12,"c0":0,"c1":20},"timeLimit":limit,
            "routes":wave["routes"],"flags":flags,
            "enemyOverrides":overrides,
            "waveId":wave["templateId"]
        }));
        self.field(
            header,
            seed,
            players,
            self.sanitize_spawns(
                wave["spawns"]
                    .as_array_mut()
                    .map(std::mem::take)
                    .unwrap_or_default(),
                None,
            ),
        )
    }
}

impl Flow {
    pub(crate) fn start_unite(&mut self, plan: UnitePlan) {
        self.game.state.phase = Phase::Unite;
        self.game.state.unite_plan = json!(plan);
        let spec = self.game.unite_opts(&plan);
        self.launch(vec![spec]);
    }

    pub(crate) fn finish_unite(&mut self) -> Result<(), String> {
        let plan: UnitePlan = serde_json::from_value(self.game.state.unite_plan.clone())
            .map_err(|e| format!("unite plan: {e}"))?;
        let result = std::mem::take(&mut self.unite_result);
        self.settle_normal(Some(&plan), Some(&result));
        Ok(())
    }
}
