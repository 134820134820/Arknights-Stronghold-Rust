use super::{
    common::SETTLE,
    phases::{Flow, FlowEvent},
    settle::{battle_coins, count_leaks, credited_kills_of, settle_bounties, stat_add},
};
use crate::{
    array,
    fields::FieldRunner,
    final_assault::{SharedBossPool, boss_pair_salt, boss_pool_hp, hidden_eligible, pair_players},
    match_state::{Match, Phase},
    number,
    waves::{bounty_spawns, build_boss_wave},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use simcore_model::rng::{Rng, derive};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BossResolution {
    pub hp: f64,
    pub team_lp: f64,
    pub overtime_applied: f64,
    pub by_player: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cumulative_damage: BTreeMap<String, f64>,
}

pub(crate) fn boss_seat(index: usize) -> (&'static str, i32) {
    if index == 0 { ("L", 0) } else { ("R", 8) }
}

pub(crate) fn perfect_boss(
    victory: bool,
    result: &crate::fields::BattleResult,
    seat: &Value,
) -> bool {
    victory && *result.synthetic() != true && seat["perfect"] == true && count_leaks(seat) == 0
}

impl Match {
    pub fn plan_boss_waves(&mut self) {
        let round = self.state.round;
        let hidden = Some(round) == self.gd.hidden_round() && round != self.gd.boss_round();
        let fresh = hidden && self.state.boss_pairs_round != Some(round);
        let previous: Option<Vec<Vec<String>>> =
            serde_json::from_value(self.state.boss_pairs.clone()).ok();
        let alive: Vec<_> = self.alive_players().collect();
        let mut rng = Rng::new(derive(self.state.seed, &boss_pair_salt(&self.gd, round)));
        let groups: Vec<Vec<String>> = pair_players(
            &alive,
            &mut rng,
            (!fresh).then_some(previous.as_deref()).flatten(),
        )
        .into_iter()
        .map(|g| g.into_iter().map(|p| p.player_id.clone()).collect())
        .collect();
        let factions = if self.wave_setup.is_null() {
            json!(self.state.factions)
        } else {
            self.wave_setup.clone()
        };
        let boss_id = if hidden {
            &self.state.hidden_boss_id
        } else {
            &self.state.boss_id
        };
        let boss_id = boss_id.as_deref().unwrap_or_default();
        // A round without a wave for its leader plans none; boss_opts reports it when the fight is asked for.
        let waves: Vec<_> = groups
            .iter()
            .map_while(|g| {
                let wave = build_boss_wave(
                    &self.gd,
                    &mut self.rng.waves,
                    &factions,
                    round,
                    boss_id,
                    self.state.is_solo || g.len() == 1,
                )
                .ok()?;
                Some(json!({"players":g,"wave":wave}))
            })
            .collect();
        self.state.boss_pairs = json!(groups);
        self.state.boss_pairs_round = Some(round);
        self.state.boss_waves = if waves.len() == groups.len() {
            json!(waves).into()
        } else {
            Value::Null.into()
        };
    }

    fn open_team_lp(&mut self) {
        self.state.team_lp = Some(self.alive_players().map(|p| p.lp.max(0.)).sum());
        for ps in self.players.iter_mut().filter(|p| p.alive) {
            ps.lp_at_final = Some(ps.lp.max(0.));
        }
    }

    pub fn boss_opts(&mut self, hidden: bool) -> Result<Vec<simcore::field::FieldInput>, String> {
        let boss = if hidden {
            &self.state.hidden_boss_id
        } else {
            &self.state.boss_id
        };
        let boss = boss.clone().ok_or("missing round boss")?;
        let kind = if hidden { "hidden" } else { "boss" };
        let round = self.state.round;
        let max_hp = self.state.boss_pool["maxHp"]
            .as_f64()
            .ok_or("missing boss pool")?;
        let groups = self.state.boss_waves.clone();
        if array(&groups).is_empty() {
            crate::waves::boss_template(&self.gd, round, &boss)?;
            return Err(format!(
                "round {round} has no planned wave for leader {boss:?}"
            ));
        }
        let mut specs = Vec::new();
        for (i, group) in array(&groups).iter().enumerate() {
            let wave = groups.parsed(i).map_err(|e| format!("boss wave: {e}"))?;
            let ids = array(&group["players"]);
            let seats: Vec<_> = ids
                .iter()
                .map(|id| {
                    self.players
                        .iter()
                        .position(|p| id == &p.player_id)
                        .ok_or("unknown boss seat")
                })
                .collect::<Result<_, _>>()?;
            let mut spawns = wave.spawns.clone();
            for (j, &seat) in seats.iter().enumerate() {
                let ps = &self.players[seat];
                let (side, _) = boss_seat(j);
                spawns.extend(bounty_spawns(
                    &self.gd,
                    round,
                    &wave,
                    &ps.bounties,
                    &ps.player_id,
                    Some(side),
                ));
            }
            let mut players = Vec::new();
            for (j, &seat) in seats.iter().enumerate() {
                let (side, col) = boss_seat(j);
                let mut input = self.battle_input(seat, side, col, &Default::default(), false);
                input["lpForBoss"] = json!(self.state.team_lp);
                let ev = self.emit_effect(seat,"onBattleStart",json!({"input":input,"kind":kind,"round":round,
                    "spawns":spawns,"waveSpawns":wave.spawns,"routes":wave.routes,"side":(ids.len() > 1).then_some(side)}));
                if let Some(updated) = ev["spawns"].as_array() {
                    spawns.clone_from(updated);
                }
                players.push(
                    ev.get("input")
                        .filter(|x| x.is_object())
                        .cloned()
                        .unwrap_or(input),
                );
            }
            let field_id = format!("b{}", i + 1);
            let seed = derive(self.state.seed, &format!("{field_id}:{round}"));
            let mut flags = self.gd.fight_flags(round);
            flags["layerGainsEnabled"] = json!(true);
            flags["enemyScale"] = self.gd.enemy_scale(round);
            let header = self.battle_header(json!({
                "fieldId":field_id,"kind":kind,"seed":seed,"rect":{"r0":0,"r1":5,"c0":0,"c1":20},
                "routes":wave.routes,
                "flags":flags,"enemyOverrides":wave.overrides,"waveId":wave.template_id,"bossId":boss,
                "boss":{"poolHp":self.state.boss_pool["hp"],"poolMax":max_hp}
            }));
            specs.push(self.field(header, seed, players, self.sanitize_spawns(&spawns, None)));
        }
        Ok(specs)
    }

    pub fn start_final_assault(
        &mut self,
        hidden: bool,
    ) -> Result<Vec<simcore::field::FieldInput>, String> {
        self.state.phase = if hidden {
            Phase::HiddenCore
        } else {
            Phase::FinalAssault
        };
        self.state.last_results.clear();
        if !hidden || self.state.team_lp.is_none() {
            self.open_team_lp();
        }
        let boss = if hidden {
            &self.state.hidden_boss_id
        } else {
            &self.state.boss_id
        };
        let boss = boss.as_deref().ok_or("missing round boss")?;
        let hp = SharedBossPool::new(
            boss_pool_hp(&self.gd, boss, Some(self.alive_players().count() as f64)),
            None,
        )
        .max_hp;
        self.state.boss_pool = json!({"hp":hp,"maxHp":hp,"byPlayer":[],"ops":[]});
        let start = self.gd.boss_overtime_start(self.state.round);
        self.state
            .deferred
            .insert("bossOvertimeStartReal".into(), json!(start));
        self.state
            .deferred
            .insert("overtimeApplied".into(), json!(0));
        self.boss_opts(hidden)
    }

    fn sync_team_lp(&mut self) {
        let Some(total) = self.state.team_lp.map(|lp| lp.round().max(0.)) else {
            return;
        };
        let mut rows: Vec<_> = self
            .players
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                p.lp_at_final
                    .filter(|_| p.alive)
                    .map(|lp| (i, lp.max(0.), 0.))
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        let base: f64 = rows.iter().map(|r| r.1).sum();
        let equal = total / rows.len() as f64;
        for (_, n, frac) in &mut rows {
            let exact = if base > 0. { total * *n / base } else { equal };
            *n = (exact + 1e-9).floor();
            *frac = exact - *n;
        }
        let left = (total - rows.iter().map(|r| r.1).sum::<f64>()).max(0.) as usize;
        rows.sort_by(|a, b| {
            b.2.total_cmp(&a.2)
                .then(self.players[a.0].seat.cmp(&self.players[b.0].seat))
        });
        for (i, (seat, lp, _)) in rows.into_iter().enumerate() {
            self.players[seat].lp = lp + f64::from(i < left);
        }
    }

    fn apply_boss_resolution(&mut self, resolution: &BossResolution) {
        self.state.boss_pool["hp"] = json!(resolution.hp);
        self.state.boss_pool["byPlayer"] = json!(resolution.by_player.iter().collect::<Vec<_>>());
        self.state
            .deferred
            .insert("overtimeApplied".into(), json!(resolution.overtime_applied));
        self.state.team_lp = Some(resolution.team_lp);
        for ps in &mut self.players {
            if let Some(&total) = resolution.cumulative_damage.get(&ps.player_id) {
                ps.stats.insert("bossDamage".into(), json!(total));
            } else if let Some(&damage) = resolution.by_player.get(&ps.player_id) {
                stat_add(ps, "bossDamage", damage);
            }
        }
    }

    pub fn settle_final(&mut self, results: &[crate::fields::FieldSettlement]) {
        let victory = number(&self.state.boss_pool["hp"]) <= 0.;
        for res in results {
            self.state.sim_errors += res.result.errors();
            for (id, pp) in res.ordered_seats() {
                if pp.is_null() {
                    continue;
                }
                self.state.last_results.push((id.into(), pp.clone()));
                let Some(seat) = self.players.iter().position(|p| p.player_id == id) else {
                    continue;
                };
                let ps = &mut self.players[seat];
                stat_add(ps, "dmgDealt", number(&pp["damageDealt"]));
                stat_add(ps, "kills", number(&pp["killed"]));
                ps.credited_kills += credited_kills_of(pp);
                let perfect = perfect_boss(victory, &res.result, pp);
                settle_bounties(ps, battle_coins(pp), perfect);
                self.emit_effect(
                    seat,
                    "onBattleResult",
                    json!({"result":pp,"lpLoss":0,"perfect":pp["perfect"] == true,"boss":true}),
                );
            }
        }
        self.sync_team_lp();
        self.state.deadline = 0.;
        self.state.overtime_at = 0.;
    }
}

impl Flow {
    pub(crate) fn plan_boss_waves(&mut self) {
        self.game.plan_boss_waves();
    }

    pub(crate) fn start_final_assault(&mut self, hidden: bool) -> Result<(), String> {
        if self.game.alive_players().next().is_none() {
            self.finish(false, false, "eliminated");
        } else {
            let specs = self.game.start_final_assault(hidden)?;
            self.launch(specs);
        }
        Ok(())
    }

    pub(crate) fn run_boss(
        &self,
        runner: FieldRunner,
    ) -> Result<(crate::fields::FieldOutput, BossResolution), String> {
        let m = &self.game;
        let mut pool = SharedBossPool::new(number(&m.state.boss_pool["maxHp"]), None);
        let mut team_lp = m.state.team_lp.ok_or("missing team life")?;
        let mut overtime_applied = 0.;
        let mut cumulative_damage: BTreeMap<_, _> = m
            .players
            .iter()
            .map(|p| {
                (
                    p.player_id.clone(),
                    p.stats.get("bossDamage").map(number).unwrap_or_default(),
                )
            })
            .collect();
        let overtime = m.state.deferred["bossOvertimeStartReal"].as_f64();
        let results = runner.run_boss(&mut pool, |pool, event, time| {
            if let Some(event) = event {
                match event[0].as_str() {
                    Some("hit") => {
                        let owner = event[2]["ownerId"].as_str();
                        let damage = pool.damage(owner, number(&event[1]));
                        // JS credits each hit to the running total across both boss rounds.
                        if let Some(total) = owner.and_then(|id| cumulative_damage.get_mut(id)) {
                            *total += damage;
                        }
                    }
                    Some("enemyLeak" | "lpLoss") => {
                        team_lp = (team_lp - number(&event[1]).max(0.)).max(0.);
                    }
                    _ => {}
                }
                return false;
            }
            let due = m.gd.boss_overtime_due(time, overtime);
            team_lp = (team_lp - (due - overtime_applied).max(0.)).max(0.);
            overtime_applied = due;
            team_lp <= 0. && pool.hp > 0.
        })?;
        Ok((
            results,
            BossResolution {
                hp: pool.hp,
                team_lp,
                overtime_applied,
                by_player: pool.by_player,
                cumulative_damage,
            },
        ))
    }

    pub(crate) fn finish_final(
        &mut self,
        results: &[crate::fields::FieldSettlement],
        resolution: &BossResolution,
    ) {
        self.game.apply_boss_resolution(resolution);
        self.game.settle_final(results);
        let m = &self.game;
        let hidden = m.state.phase == Phase::HiddenCore;
        let victory = resolution.hp <= 0.;
        let eligible = self.can_open_hidden(resolution);
        self.queue(
            SETTLE,
            FlowEvent::AfterBoss {
                hidden,
                victory,
                eligible,
            },
        );
    }

    pub(crate) fn can_open_hidden(&self, resolution: &BossResolution) -> bool {
        let m = &self.game;
        m.state.phase == Phase::FinalAssault
            && resolution.hp <= 0.
            && m.state.hidden_boss_id.is_some()
            && hidden_eligible(&m.gd, m.state.hidden_layer_sum, resolution.team_lp)
    }

    pub(crate) fn after_boss(&mut self, hidden: bool, victory: bool, eligible: bool) {
        if eligible {
            self.game.state.hidden_reached = true;
            self.game.state.boss_pool = Value::Null;
            self.start_round(self.game.gd.hidden_round().unwrap());
        } else if hidden {
            self.finish(true, victory, "victory");
        } else {
            self.finish(victory, false, if victory { "victory" } else { "defeat" });
        }
    }
}
