use super::{
    common::SETTLE,
    phases::{Flow, FlowEvent},
};
use crate::{
    array,
    bonds_meta::layer_gain_room,
    entries,
    match_state::{Match, Phase},
    number,
    player_state::PlayerState,
    results::{Outcome, build_result},
    unite::{UnitePlan, survivor_counts},
};
use serde_json::{Value, json};

pub(crate) use crate::fields::count_leaks;

pub(crate) fn credited_kills_of(result: &Value) -> f64 {
    if let Some(kills) = result["creditedKills"]
        .as_f64()
        .filter(|n| *n >= 0. && n.fract() == 0.)
    {
        return kills;
    }
    array(&result["unitStats"])
        .iter()
        .filter_map(|u| u["kills"].as_f64())
        .map(|n| n.trunc().max(0.))
        .sum()
}

pub(crate) fn stat_add(ps: &mut PlayerState, key: &str, add: f64) {
    ps.stats
        .insert(key.into(), json!(number(&ps.stats[key]) + add));
}

/// Statistics that ordinary rounds and leader battles both count.
pub(crate) fn add_battle_stats(ps: &mut PlayerState, result: &Value, perfect: bool) {
    stat_add(ps, "leaks", count_leaks(result) as f64);
    stat_add(ps, "kills", number(&result["killed"]));
    stat_add(ps, "dmgDealt", number(&result["damageDealt"]));
    stat_add(ps, "healing", number(&result["healingDone"]));
    if perfect {
        stat_add(ps, "perfectRounds", 1.);
    }
    ps.credited_kills += credited_kills_of(result);
}

pub(crate) fn battle_coins(result: &Value) -> f64 {
    number(&result["coins"]).trunc().max(0.)
}

fn round_coins(normal: &Value, aid: &Value) -> f64 {
    let mut coins = battle_coins(normal) + battle_coins(aid);
    // Both fields report the same persistent chest. Its last observed outcome settles the round.
    for chest in array(&aid["commandChests"]) {
        if !chest["id"].is_null()
            && (chest["alive"] == false || chest["paid"].as_f64().unwrap_or(0.) > 0.)
            && let Some(first) = array(&normal["commandChests"])
                .iter()
                .find(|c| c["id"] == chest["id"])
        {
            coins -= first["paid"].as_f64().unwrap_or(0.);
        }
    }
    coins
}

pub(crate) fn perfect_normal(result: &Value) -> bool {
    result["perfect"] != false && count_leaks(result) == 0
}

pub(crate) fn settle_bounties(ps: &mut PlayerState, mut coins: f64, perfect: bool) {
    if perfect {
        coins += ps
            .bounties
            .iter()
            .filter(|b| b["card"]["payout"] == "perfect")
            .map(|b| number(&b["card"]["coin"]))
            .sum::<f64>();
    }
    if coins > 0. {
        ps.pending_funds += coins;
        stat_add(ps, "fundsGained", coins);
    }
    age_bounties(ps);
}

fn age_bounties(ps: &mut PlayerState) {
    for bounty in &mut ps.bounties {
        bounty["roundsLeft"] = json!(number(&bounty["roundsLeft"]) - 1.);
    }
    ps.bounties.retain(|b| number(&b["roundsLeft"]) > 0.);
}

impl Match {
    /// Age the bounties of a round whose battle report is missing.
    pub fn expire_observed_bounties(&mut self, seat: usize) {
        age_bounties(&mut self.players[seat]);
    }

    /// One seat's report cannot tell its life points in a team: teammates heal and rescue each other and share the
    /// leader's life pool.
    pub fn needs_team_lp_readback(&self) -> bool {
        !self.state.is_solo && self.players.len() > 1
    }

    /// Settle one seat from a reported battle result.
    pub fn settle_observed(
        &mut self,
        seat: usize,
        result: Value,
        victory: Option<bool>,
    ) -> Result<(), String> {
        let ps = self.players.get(seat).ok_or("invalid seat")?;
        self.state.last_results = vec![(ps.player_id.clone(), result.clone())];
        if self.gd.is_leader_round(self.state.round) {
            let perfect =
                super::boss_rounds::perfect_boss(victory.ok_or("boss victory required")?, &result);
            self.settle_boss_seat(seat, &result, perfect);
        } else {
            self.reconcile_command_chests(seat, &result);
            self.settle_seats(None, None, Some(seat));
        }
        Ok(())
    }

    /// Layers a seat gained in an ordinary or leader battle, with the rewards their steps pay.
    fn apply_battle_layers(&mut self, seat: usize, result: &Value) {
        for (bond, n) in entries(&result["layerGains"]) {
            if self.gd.bond(bond).is_none() || self.gd.no_stack(bond) {
                continue;
            }
            let before = self.players[seat].layers.get(bond).copied().unwrap_or(0.);
            let add = layer_gain_room(before, number(n).floor());
            if add <= 0. {
                continue;
            }
            self.players[seat].layers.insert(bond.into(), before + add);
            self.emit_effect(
                seat,
                "onLayers",
                json!({"bondId":bond,"from":before,"to":before+add,"reason":"battle"}),
            );
        }
    }

    /// What a seat's own battle leaves behind, in an ordinary round or against a leader: its layers, then the
    /// effects at the end of a battle, which may turn part of its temporary layers into fixed ones. The rest is gone.
    pub(crate) fn settle_battle_effects(&mut self, seat: usize, event: Value) -> Value {
        self.apply_battle_layers(seat, &event["result"]);
        let temp: serde_json::Map<_, _> = entries(&event["result"]["tempLayerGains"])
            .filter_map(|(bond, n)| {
                self.gd.bond(bond).filter(|_| !self.gd.no_stack(bond))?;
                let add = n.as_f64()?.floor().min(1e4);
                (add > 0.).then(|| (bond.to_owned(), json!(add)))
            })
            .collect();
        if !temp.is_empty() {
            self.players[seat]
                .deferred
                .insert("tempLayers".into(), Value::Object(temp));
        }
        let event = self.emit_effect(seat, "onBattleResult", event);
        self.players[seat].deferred.shift_remove("tempLayers");
        event
    }

    pub fn settle(
        &mut self,
        plan: Option<&UnitePlan>,
        unite_result: Option<&crate::fields::BattleResult>,
    ) {
        self.settle_seats(plan, unite_result, None);
    }

    fn settle_seats(
        &mut self,
        plan: Option<&UnitePlan>,
        unite_result: Option<&crate::fields::BattleResult>,
        only: Option<usize>,
    ) {
        self.state.phase = Phase::Settle;
        for p in &mut self.players {
            p.pending_layer_gains = None;
            p.pending_temp_layers = None;
        }
        let survivors = plan
            .zip(unite_result)
            .map(|(p, r)| survivor_counts(p, r.seats(), r.unspawned()));
        self.state.unite_result_view = match (plan, &survivors) {
            (Some(plan), Some(survivors)) if !plan.leakers.is_empty() => json!({
                "through":plan.leakers.iter().map(|id|survivors.get(id).copied().unwrap_or(0)).sum::<usize>(),
                "helpers":plan.helpers,"leakers":plan.leakers,"losses":{}
            }),
            _ => Value::Null,
        };
        let cap = self.gd.lp_cap_per_round();
        let defer_loss = only.is_some() && self.needs_team_lp_readback();
        for seat in 0..self.players.len() {
            let ps = &mut self.players[seat];
            if !ps.alive || only.is_some_and(|i| i != seat) {
                continue;
            }
            let id = ps.player_id.clone();
            // onBattleResult only reads the report: lend it to the event and put it back.
            let index = self
                .state
                .last_results
                .iter()
                .position(|(pid, _)| *pid == id);
            let r = index.map_or_else(crate::fields::empty_per_player, |i| {
                self.state.last_results[i].1.take()
            });
            let counted = count_leaks(&r);
            let loss = survivors
                .as_ref()
                .filter(|_| plan.is_some_and(|p| p.leakers.contains(&id)))
                .map(|m| m.get(&id).copied().unwrap_or(0))
                .unwrap_or(counted);
            // Teammates may still catch these leaks, so they must not eliminate the seat.
            let loss = if defer_loss {
                0.
            } else {
                (loss as f64).min(f64::from(cap))
            };
            if !self.state.unite_result_view.is_null() {
                self.state.unite_result_view["losses"][&id] = json!(loss);
            }
            let perfect = perfect_normal(&r);
            ps.lp -= loss;
            stat_add(ps, "lpLost", loss);
            add_battle_stats(ps, &r, perfect);
            if loss > 0. || counted > 0 {
                ps.stats.insert("perfectStreak".into(), json!(0));
            } else {
                stat_add(ps, "perfectStreak", 1.);
            }
            let up = unite_result.map_or(&Value::Null, |u| u.seat(&id));
            if !up.is_null() {
                stat_add(ps, "kills", number(&up["killed"]));
                stat_add(ps, "dmgDealt", number(&up["damageDealt"]));
            }
            ps.credited_kills += credited_kills_of(up);
            settle_bounties(ps, round_coins(&r, up), perfect);

            let mut event = json!({"result":null,"lpLoss":loss,"perfect":perfect,"unite":null});
            event["result"] = r;
            if let Some(extra) = unite_result {
                event["unite"] = extra.to_value();
            }
            let mut event = self.settle_battle_effects(seat, event);
            if let Some(i) = index {
                self.state.last_results[i].1 = event["result"].take();
            }
            self.recompute_player(seat);
        }
        self.eliminate_broken();
        self.fields.clear();
    }

    pub(crate) fn eliminate_broken(&mut self) {
        for seat in 0..self.players.len() {
            if self.players[seat].alive && self.players[seat].lp <= 0. {
                self.players[seat].lp = 0.;
                self.eliminate_player(seat, self.state.round);
            }
        }
    }
}

impl Flow {
    pub(crate) fn settle_normal(
        &mut self,
        plan: Option<&UnitePlan>,
        result: Option<&crate::fields::BattleResult>,
    ) {
        self.game.settle(plan, result);
        self.queue(SETTLE, FlowEvent::AfterSettle);
    }

    pub(crate) fn after_settle(&mut self) {
        if self.game.alive_players().next().is_none() {
            self.finish(false, false, "eliminated");
        } else {
            self.start_round(self.game.state.round + 1);
        }
    }

    pub(crate) fn finish(&mut self, victory: bool, hidden_cleared: bool, reason: &str) {
        let m = &mut self.game;
        m.state.ended = true;
        m.state.phase = Phase::Result;
        let outcome = Outcome {
            victory,
            hidden_cleared,
            hidden_reached: m.state.hidden_reached,
            reason: reason.into(),
        };
        m.state.outcome = json!(outcome);
        self.result = build_result(m, &outcome);
    }
}
