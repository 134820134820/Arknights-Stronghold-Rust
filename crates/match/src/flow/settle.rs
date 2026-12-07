use super::{common::SETTLE, phases::Flow};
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
    for bounty in &mut ps.bounties {
        bounty["roundsLeft"] = json!(number(&bounty["roundsLeft"]) - 1.);
    }
    ps.bounties.retain(|b| number(&b["roundsLeft"]) > 0.);
}

impl Match {
    pub fn settle(
        &mut self,
        plan: Option<&UnitePlan>,
        unite_result: Option<&crate::fields::BattleResult>,
    ) {
        self.state.phase = Phase::Settle;
        for p in &mut self.players {
            p.pending_layer_gains = None;
            p.pending_temp_layers = None;
        }
        let survivors = plan
            .zip(unite_result)
            .filter(|(_, r)| *r.synthetic() != true)
            .map(|(p, r)| survivor_counts(p, r.seats(), r.unspawned()));
        self.state.unite_result_view = match (plan, &survivors) {
            (Some(plan), Some(survivors)) if !plan.leakers.is_empty() => json!({
                "through":plan.leakers.iter().map(|id|survivors.get(id).copied().unwrap_or(0)).sum::<usize>(),
                "helpers":plan.helpers,"leakers":plan.leakers,"losses":{}
            }),
            _ => Value::Null,
        };
        let cap = self.gd.lp_cap_per_round();
        for seat in 0..self.players.len() {
            let ps = &mut self.players[seat];
            if !ps.alive {
                continue;
            }
            let id = ps.player_id.clone();
            let r = self
                .state
                .last_results
                .iter()
                .find(|(pid, _)| *pid == id)
                .map(|(_, r)| r.clone())
                .unwrap_or_else(crate::fields::empty_per_player);
            let counted = count_leaks(&r);
            let loss = survivors
                .as_ref()
                .filter(|_| plan.is_some_and(|p| p.leakers.contains(&id)))
                .map(|m| m.get(&id).copied().unwrap_or(0))
                .unwrap_or(counted);
            let loss = (loss as f64).min(f64::from(cap));
            if !self.state.unite_result_view.is_null() {
                self.state.unite_result_view["losses"][&id] = json!(loss);
            }
            let perfect = perfect_normal(&r);
            ps.lp -= loss;
            stat_add(ps, "lpLost", loss);
            stat_add(ps, "leaks", counted as f64);
            stat_add(ps, "kills", number(&r["killed"]));
            stat_add(ps, "dmgDealt", number(&r["damageDealt"]));
            stat_add(ps, "healing", number(&r["healingDone"]));
            if perfect {
                stat_add(ps, "perfectRounds", 1.);
            }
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
            ps.credited_kills += credited_kills_of(&r) + credited_kills_of(up);
            settle_bounties(ps, round_coins(&r, up), perfect);

            for (bond, n) in entries(&r["layerGains"]) {
                if self.gd.bond(bond).is_none()
                    || self.gd.no_stack(bond)
                    || self.bond_disabled_in_draw(bond)
                {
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
            let temp: serde_json::Map<_, _> = entries(&r["tempLayerGains"])
                .filter_map(|(bond, n)| {
                    self.gd
                        .bond(bond)
                        .filter(|_| !self.gd.no_stack(bond) && !self.bond_disabled_in_draw(bond))?;
                    let add = n.as_f64()?.floor().min(1e4);
                    (add > 0.).then(|| (bond.to_owned(), json!(add)))
                })
                .collect();
            if !temp.is_empty() {
                self.players[seat]
                    .deferred
                    .insert("tempLayers".into(), json!(temp));
            }
            self.emit_effect(
                seat,
                "onBattleResult",
                json!({"result":r,"lpLoss":loss,"perfect":perfect,"unite":unite_result.map(|u| u.recording())}),
            );
            self.players[seat].deferred.shift_remove("tempLayers");
            self.recompute_player(seat);
        }
        self.eliminate_broken();
        self.fields.clear();
        self.set_deadline(Some(f64::from(SETTLE) / 1000.), self.solo_untimed());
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
        m.set_deadline(None, false);
        m.clock.dispose();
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
