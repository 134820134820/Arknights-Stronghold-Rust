use crate::{
    array,
    band_commands::{command_skill, params_of},
    bonds_meta::piece_bonds,
    effects_meta::price_delta,
    int, map_piece,
    match_state::Match,
    number,
    player::{acquire::ItemGain, economy::bump},
    player_state::{PieceKind, PlayerState},
    shuffle, truthy,
};
use serde_json::{Map, Value, json};

/// 娜仁图亚 gain_bond_cnt_shop_up_discount: the bond gains counted toward the discount, and the shop level
/// that took it.
const DISCOUNT_COUNT: &str = "command:discount";
const DISCOUNT_DONE_LEVEL: &str = "command:discount:doneLevel";

/// The gains counted toward the next 娜仁图亚 discount at shop `level`. Gains carry across shop upgrades
/// until the discount triggers; the level that took it shows the full count, and a later level starts at 0.
pub(crate) fn shop_discount_progress(counters: &Map<String, Value>, level: i32) -> f64 {
    let done = counters.get(DISCOUNT_DONE_LEVEL).map_or(0., number);
    if done > 0. && done < f64::from(level) {
        0.
    } else {
        counters.get(DISCOUNT_COUNT).map_or(0., number)
    }
}

pub(crate) struct CommandPlan {
    /// Active bonds or who stands on the board chose the outcome.
    pub reads_lineup: bool,
    pub cooldown: Option<f64>,
    action: CommandAction,
}

enum CommandAction {
    Mark(Value),
    Discount(Value),
    /// The last field: whether the new slot is frozen (`None` follows the shop).
    Replace(usize, &'static str, String, Option<bool>),
    Copy(String, Vec<String>),
    Layers(Vec<String>, f64),
    Promote(u64),
    Gold(f64),
    Trigger(u64, String),
    Transform(u64, String),
    Exchange(usize, f64, f64),
    Take(Vec<usize>),
    Sell(u64, Vec<String>, f64),
    Refresh(Vec<String>),
    TagEquip(usize, Value),
    Gain(Vec<String>),
}

fn slots_of(ps: &PlayerState) -> Vec<usize> {
    ps.shop
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s["kind"] == "chess" && !truthy(&s["sold"]))
        .map(|(i, _)| i)
        .collect()
}

fn matches(ps: &PlayerState, gd: &crate::gamedata::GameData, id: &Value, bond: &Value) -> bool {
    id.as_str()
        .and_then(|id| ps.chess(gd, id))
        .is_some_and(|r| array(&r["bonds"]).contains(bond))
}

/// The visible mark identifies the target. Its deterministic effect comes
/// from the same skill and round for both a cast and a public forecast.
fn unit_mark(key: &str, params: &Value, uid: u64, round: i32) -> Option<Value> {
    match key {
        "skill_garr_event_extra_exec" => Some(json!({
            "uid": uid, "event": params["event"].as_str().unwrap_or_default(),
            "count": params["count"]
        })),
        "skill_layer_limit_grow_round" => Some(json!({"uid":uid, "layerCapBonus":round})),
        _ => None,
    }
}

const EXCHANGE_LP: &str = "skill_drop_hp_to_low_gain_coin";

impl Match {
    /// The equipped command trades life points with a living teammate who has fewer.
    pub fn command_needs_ally_health(&self, seat: usize) -> bool {
        command_skill(&self.gd, &self.players[seat]).is_some_and(|skill| {
            array(&skill["buffs"])
                .iter()
                .any(|buff| buff["key"] == EXCHANGE_LP)
        })
    }

    /// Give the command marks that were read off the board the effect they stand for.
    pub fn restore_observed_unit_marks(&mut self, seat: usize) {
        let ps = &mut self.players[seat];
        if ps.command_marks.is_empty() {
            return;
        }
        let skill = command_skill(&self.gd, ps);
        for mark in ps.command_marks.iter_mut().filter(|m| m["id"].is_null()) {
            let Some(fields) = mark.as_object_mut() else {
                continue;
            };
            fields.remove("event");
            fields.remove("layerCapBonus");
            let (Some(skill), Some(uid)) = (skill, mark["uid"].as_u64()) else {
                continue;
            };
            if !mark["tag"].is_null() {
                continue;
            }
            for buff in array(&skill["buffs"]) {
                let key = buff["key"].as_str().unwrap_or_default();
                let params = Value::Object(params_of(buff));
                if let Some(data) = unit_mark(key, &params, uid, self.state.round)
                    && mark["count"] == data["count"]
                {
                    *mark = data;
                    mark["round"] = json!(self.state.round);
                    break;
                }
            }
        }
    }

    fn mark_command(&mut self, seat: usize, mut data: Value) {
        data["id"] = json!(self.state.next_uid());
        data["round"] = json!(self.state.round);
        self.players[seat].command_marks.push(data);
    }

    pub(crate) fn command_plan(
        &self,
        rng: &mut simcore_model::rng::Rng,
        seat: usize,
        skill: &Value,
        target: &Value,
    ) -> Option<CommandPlan> {
        let roll =
            |rng: &mut _, max, tier, bond: Option<&str>, filter: Option<&dyn Fn(&str) -> bool>| {
                self.select_chess(rng, seat, max, tier, bond, filter, false, &[])
            };
        let ps = &self.players[seat];
        let uid = target["uid"].as_u64();
        let piece = uid.and_then(|u| map_piece(ps, u));
        let idx = target["slot"].as_u64().map(|i| i as usize);
        let slot = idx.and_then(|i| ps.shop.slots.get(i));
        let level = ps.shop.level;
        let mut cooldown = None;
        for buff in array(&skill["buffs"]) {
            let p = Value::Object(params_of(buff));
            let n = |key: &str| number(&p[key]);
            let count = usize::try_from(int(&p["count"]).unwrap_or(0)).unwrap_or(0);
            let event = || p["event"].as_str().unwrap_or_default().to_owned();
            let key = buff["key"].as_str().unwrap_or_default();
            let action = match key {
                "skill_mark_char_inst_tag" => {
                    CommandAction::Mark(json!({"uid":uid?, "tag":p["tag"]}))
                }
                "skill_mark_pos_grow_use_cnt" => CommandAction::Mark(
                    json!({"row":target["row"],"col":target["col"],"tag":p["tag"]}),
                ),
                "skill_add_pos_effect_enemy" => CommandAction::Mark(
                    json!({"row":target["row"],"col":target["col"],"enemyId":p["enemy_id"],"coin":p["coin"],"persistent":true}),
                ),
                "skill_next_equip_buy_discount" => {
                    CommandAction::Discount(json!({"remaining":p["times"],"amount":p["count"]}))
                }
                "skill_transform_char_same_tier" => CommandAction::Replace(
                    idx?,
                    "chess",
                    roll(
                        rng,
                        6,
                        Some(self.gd.tier_of(slot?["id"].as_str()?)),
                        None,
                        None,
                    )?,
                    // The replaced slot thaws while the rest of a frozen shop stays frozen.
                    Some(false),
                ),
                "skill_copy_char_with_equip" => {
                    let p = piece?;
                    CommandAction::Copy(
                        p.id.clone(),
                        p.items.iter().flatten().map(|i| i.id.clone()).collect(),
                    )
                }
                "skill_act_bond_grow_garr_cnt" => {
                    let bonds: Vec<_> = piece_bonds(&self.gd, ps, piece?)
                        .into_iter()
                        .filter(|id| ps.bonds.get(id).is_some_and(|b| b.active))
                        .collect();
                    if bonds.is_empty() {
                        return None;
                    }
                    CommandAction::Layers(bonds, n("initial_count"))
                }
                "skill_upgrade_char" => CommandAction::Promote(uid?),
                "skill_gain_gold_cd_by_gold" => {
                    let gold =
                        n("mingold") + (rng.draw() * (n("maxgold") - n("mingold") + 1.)).floor();
                    cooldown = Some(gold);
                    CommandAction::Gold(gold)
                }
                "skill_trigger_garr_event" => CommandAction::Trigger(uid?, event()),
                "skill_transform_char_up_tier" => CommandAction::Transform(
                    uid?,
                    roll(
                        rng,
                        6,
                        Some((self.gd.tier_of(&piece?.id) + 1).min(6)),
                        None,
                        None,
                    )?,
                ),
                EXCHANGE_LP => {
                    let (i, other) = self
                        .players
                        .iter()
                        .enumerate()
                        .filter(|(i, p)| *i != seat && p.alive)
                        .min_by(|(_, a), (_, b)| a.lp.total_cmp(&b.lp).then(a.seat.cmp(&b.seat)))?;
                    let lost = ps.lp - other.lp;
                    if lost <= 0. {
                        return None;
                    }
                    CommandAction::Exchange(i, lost, n("max_count").min(lost))
                }
                "skill_take_shop_char" | "skill_gain_all_shop_char" => {
                    let mut slots = slots_of(ps);
                    shuffle(rng, &mut slots);
                    if key == "skill_take_shop_char" {
                        slots.truncate(count);
                    }
                    if slots.is_empty() {
                        return None;
                    }
                    CommandAction::Take(slots)
                }
                "skill_sell_char_bond_layer" => {
                    let bonds = self
                        .gd
                        .bond_ids
                        .iter()
                        .filter(|&id| ps.bonds.get(id).is_some_and(|b| b.active))
                        .cloned()
                        .collect();
                    CommandAction::Sell(uid?, bonds, f64::from(self.gd.tier_of(&piece?.id)))
                }
                "skill_refresh_shop_high_tier"
                | "skill_refresh_shop_bond_char"
                | "skill_refresh_shop_board_char" => {
                    let gd = &self.gd;
                    let ids: Vec<_> = ps
                        .board
                        .iter()
                        .filter(|(_, p)| p.kind == PieceKind::Chess)
                        .map(|(_, p)| gd.base_id_of(&p.id).into_owned())
                        .collect();
                    let filter = |id: &str| ids.iter().any(|s| *s == gd.base_id_of(id));
                    let (max, tier, bond, filter): (_, _, _, Option<&dyn Fn(&str) -> bool>) =
                        match key {
                            "skill_refresh_shop_high_tier" => (
                                6,
                                Some((level + int(&p["lv_up"]).unwrap_or(0)).min(6)),
                                None,
                                None,
                            ),
                            "skill_refresh_shop_bond_char" => {
                                (level, None, p["bond"].as_str(), None)
                            }
                            _ => (level, None, None, Some(&filter)),
                        };
                    let count = int(&p["count"])
                        .or_else(|| int(&gd.shop_slots(level)["chess"]))
                        .unwrap_or(0);
                    let rolled: Vec<_> = (0..count)
                        .filter_map(|_| roll(rng, max, tier, bond, filter))
                        .collect();
                    if key == "skill_refresh_shop_high_tier" && rolled.len() < count as usize {
                        return None;
                    }
                    CommandAction::Refresh(rolled)
                }
                "skill_change_shop_equip" => {
                    let i = ps
                        .shop
                        .extra
                        .get("layout")
                        .and_then(|v| v["chess"].as_u64())
                        .or_else(|| self.gd.shop_slots(level)["chess"].as_u64())
                        .unwrap_or(0) as usize;
                    let old = ps.shop.slots.get(i).and_then(|s| s["id"].as_str());
                    let stock = self.owned_stock();
                    let owned: Vec<_> = stock.iter().collect();
                    let new = self.item_pool.roll_shop_item(rng, level, &owned, old)?;
                    CommandAction::Replace(i, "item", new.to_owned(), None)
                }
                "skill_mark_shop_equip_tag" => {
                    CommandAction::TagEquip(idx?, json!({"tag":p["tag"],"itemId":slot?["id"]}))
                }
                "skill_remove_gain_bond_char" => {
                    let shop = truthy(&p["in_shop"]);
                    let old = if shop {
                        slot?["id"].as_str()?
                    } else {
                        &piece?.id
                    };
                    let new = roll(rng, self.gd.tier_of(old), None, p["bond"].as_str(), None)?;
                    if shop {
                        CommandAction::Replace(idx?, "chess", new, None)
                    } else {
                        CommandAction::Transform(uid?, new)
                    }
                }
                "skill_gain_bond_char" => {
                    let ids: Vec<_> = (0..count)
                        .filter_map(|_| roll(rng, level, None, p["bond"].as_str(), None))
                        .collect();
                    if ids.is_empty() {
                        return None;
                    }
                    CommandAction::Gain(ids)
                }
                "skill_garr_event_extra_exec" | "skill_layer_limit_grow_round" => {
                    CommandAction::Mark(unit_mark(key, &p, uid?, self.state.round)?)
                }
                _ => continue,
            };
            let reads_lineup = matches!(
                key,
                "skill_act_bond_grow_garr_cnt"
                    | "skill_sell_char_bond_layer"
                    | "skill_refresh_shop_board_char"
            );
            return Some(CommandPlan {
                reads_lineup,
                cooldown,
                action,
            });
        }
        None
    }

    pub(crate) fn apply_command_plan(&mut self, seat: usize, plan: CommandPlan) {
        if plan.reads_lineup {
            self.lineup(seat);
        }
        match plan.action {
            CommandAction::Mark(data) => self.mark_command(seat, data),
            CommandAction::Discount(data) => self.players[seat].command_discounts.push(data),
            CommandAction::Replace(i, kind, id, frozen) => {
                self.set_shop_slot(seat, i, kind, Some(&id), None, frozen);
            }
            CommandAction::Copy(id, items) => {
                let copy = self.acquire_chess(seat, &id, true, "command");
                for id in items {
                    let item = self.acquire_item(
                        seat,
                        &id,
                        ItemGain {
                            source: "command",
                            displayed: true,
                            defer_merge: true,
                            ..Default::default()
                        },
                    );
                    if let Some((item, copy)) = item.zip(copy) {
                        self.equip_direct(seat, item, copy);
                    }
                }
            }
            CommandAction::Layers(bonds, n) => {
                for bond in bonds {
                    self.add_layers(seat, &bond, n, true, "command");
                }
            }
            CommandAction::Promote(uid) => {
                self.promote(seat, uid);
            }
            CommandAction::Gold(n) => {
                self.players[seat].add_funds(n);
            }
            CommandAction::Trigger(uid, evt) => {
                self.trigger_garrisons(seat, uid, &evt);
            }
            CommandAction::Transform(uid, id) => {
                self.transform_chess(seat, uid, &id);
            }
            CommandAction::Exchange(other, lost, gold) => {
                let lp = self.players[other].lp;
                let id = self.players[other].player_id.clone();
                let ps = &mut self.players[seat];
                ps.lp = lp;
                bump(&mut ps.stats, "lpLost", lost);
                ps.add_funds(gold);
                self.mark_command(seat, json!({"healPlayerId":id,"heal":lost}));
            }
            CommandAction::Take(indices) => {
                for i in indices {
                    if let Some(id) = self.players[seat].shop.slots[i]["id"]
                        .as_str()
                        .map(str::to_owned)
                    {
                        self.set_shop_slot(seat, i, "chess", None, None, None);
                        self.acquire_chess(seat, &id, true, "command");
                    }
                }
            }
            CommandAction::Sell(uid, bonds, tier) => {
                let _ = self.sell(seat, uid);
                for bond in bonds {
                    self.add_layers(seat, &bond, tier, false, "command");
                }
            }
            CommandAction::Refresh(ids) => {
                self.players[seat].shop.frozen = false;
                self.roll_shop(seat, false);
                // 奇迹 fills the last operator slot when the refresh settles.
                for (i, id) in slots_of(&self.players[seat]).into_iter().zip(ids) {
                    self.set_shop_slot(seat, i, "chess", Some(&id), None, None);
                }
                self.after_refresh(seat, true, 0.);
            }
            CommandAction::TagEquip(i, data) => {
                self.set_shop_slot(seat, i, "item", None, None, None);
                self.mark_command(seat, data);
            }
            CommandAction::Gain(ids) => {
                for id in ids {
                    self.acquire_chess(seat, &id, true, "command");
                }
            }
        }
    }

    pub(crate) fn command_passive(&mut self, seat: usize, hook: &str, ev: &mut Value) {
        let gd = self.gd.clone();
        let Some(s) = command_skill(&gd, &self.players[seat]) else {
            return;
        };
        let id = s["effectId"].as_str().unwrap();
        let round = self.state.round;
        let buffs = |key: &'static str| {
            array(&s["buffs"])
                .iter()
                .filter(move |b| b["key"] == key)
                .map(|b| Value::Object(params_of(b)))
        };
        let level = self.players[seat].shop.level;
        let band = self.players[seat].band_id.clone().unwrap_or_default();
        let source = format!("band:{band}");
        match hook {
            "onBattleResult" => {
                let p = self.players[seat].player_id.clone();
                self.reconcile_command_chests(seat, &ev["result"]);
                self.reconcile_command_chests(seat, &ev["unite"]["perPlayer"][p]);
            }
            "onPrepStart" => {
                for _ in buffs("prep_start_random_equip_in_round").filter(|p| p["round"] == round) {
                    if let Some(id) = self.roll_item_id(None, Some(level), 6, 6, &[]) {
                        self.acquire_item(
                            seat,
                            &id,
                            ItemGain {
                                source: &source,
                                ..Default::default()
                            },
                        );
                    }
                }
                let band = self.players[seat]
                    .band_id
                    .as_deref()
                    .and_then(|id| self.gd.band(id));
                let choices: Vec<_> = band
                    .into_iter()
                    .flat_map(|b| array(&b["buffs"]))
                    .filter(|b| b["key"] == "gain_band_skill_from_pool_in_prep")
                    .filter_map(|b| params_of(b).remove("choice_event"))
                    .collect();
                for id in choices.iter().filter_map(Value::as_str) {
                    self.open_skill_change_draft(seat, id);
                }
            }
            "onPrepEnd" => {
                for p in buffs("skill_cost_round_grow_reset_on_use") {
                    let cost = &mut self.players[seat].command["records"][id]["currentCost"];
                    *cost = json!((number(cost) - number(&p["delta"])).max(0.));
                }
                let marks = self.players[seat].command_marks.clone();
                for m in marks
                    .iter()
                    .filter(|m| m["round"] == round && !truthy(&m["prepApplied"]))
                {
                    if let Some((uid, event)) = m["uid"].as_u64().zip(m["event"].as_str()) {
                        for _ in 0..int(&m["count"]).unwrap_or(0) {
                            self.trigger_garrisons(seat, uid, event);
                        }
                    }
                    if let Some(other) = self
                        .players
                        .iter_mut()
                        .find(|p| p.alive && m["healPlayerId"] == p.player_id)
                    {
                        other.lp = (other.lp + number(&m["heal"])).min(f64::from(
                            self.gd
                                .start_lp(other.band_id.as_deref().unwrap_or_default()),
                        ));
                    }
                    if let Some(mark) = self.players[seat]
                        .command_marks
                        .iter_mut()
                        .find(|t| t["id"] == m["id"])
                    {
                        mark["prepApplied"] = json!(true);
                    }
                }
            }
            "onGain" if ev["kind"] == "chess" => {
                // Gains carry across shop levels: 1/3 at level I stays 1/3 after the upgrade to II. The discount
                // applies to the current level's upgrade price, at most once per level; at the maximum shop level
                // nothing is counted.
                let max_level = self.gd.max_shop_level();
                for p in buffs("gain_bond_cnt_shop_up_discount") {
                    let ps = &mut self.players[seat];
                    if level >= max_level
                        || !matches(ps, &self.gd, &ev["piece"]["id"], &p["bond"])
                        || ps.counters.get(DISCOUNT_DONE_LEVEL).map_or(0., number)
                            == f64::from(level)
                    {
                        continue;
                    }
                    let total = number(&p["count"]);
                    let next = shop_discount_progress(&ps.counters, level) + 1.;
                    if next >= total {
                        ps.counters.insert(DISCOUNT_COUNT.into(), json!(total));
                        ps.counters.insert(DISCOUNT_DONE_LEVEL.into(), json!(level));
                        ps.shop.upgrade_price =
                            json!((number(&ps.shop.upgrade_price) - number(&p["value"])).max(0.));
                    } else {
                        ps.counters.insert(DISCOUNT_COUNT.into(), json!(next));
                        ps.counters.remove(DISCOUNT_DONE_LEVEL);
                    }
                }
            }
            "onPrice" if ev["kind"] == "item" => {
                let discount: f64 = self.players[seat]
                    .command_discounts
                    .iter()
                    .filter(|d| number(&d["remaining"]) > 0.)
                    .map(|d| number(&d["amount"]))
                    .sum();
                price_delta(ev, -discount);
            }
            "onBuy" if ev["kind"] == "item" => {
                for d in &mut self.players[seat].command_discounts {
                    let n = number(&d["remaining"]);
                    if n > 0. {
                        d["remaining"] = json!(n - 1.);
                    }
                }
            }
            "onBuy" => {
                for p in buffs("skill_cost_reduce_on_buy_bond") {
                    let ps = &mut self.players[seat];
                    if matches(ps, &self.gd, &ev["slot"]["id"], &p["bond"]) {
                        let cost = &mut ps.command["records"][id]["currentCost"];
                        *cost = json!((number(cost) - number(&p["count"])).max(0.));
                    }
                }
                for p in buffs("buy_bond_char_cnt_gain_equip") {
                    let ps = &mut self.players[seat];
                    if !matches(ps, &self.gd, &ev["slot"]["id"], &p["bond"]) {
                        continue;
                    }
                    let key = format!("command:buy:{id}");
                    bump(&mut ps.counters, &key, 1.);
                    if number(&ps.counters[&key]) % number(&p["count"]) == 0. {
                        for _ in 0..int(&p["count2"]).unwrap_or(0) {
                            if let Some(id) = self.roll_item_id(None, None, level, 6, &[]) {
                                self.acquire_item(
                                    seat,
                                    &id,
                                    ItemGain {
                                        source: &source,
                                        ..Default::default()
                                    },
                                );
                            }
                        }
                    }
                }
            }
            "onRefresh" => {
                for p in buffs("n_round_refresh_cnt_gain_coin") {
                    let ps = &mut self.players[seat];
                    if f64::from(round) % number(&p["round"]) == 0.
                        && number(&ps.round["refreshes"]) <= number(&p["refresh_count"])
                    {
                        ps.add_funds(number(&p["coin"]));
                    }
                }
            }
            "onMerge" if ev["kind"] == "chess" => {
                for p in buffs("promote_char_extra_award") {
                    let ps = &mut self.players[seat];
                    bump(&mut ps.round, "command:promote", 1.);
                    if number(&ps.round["command:promote"]) <= number(&p["n"]) {
                        for _ in 0..int(&p["count"]).unwrap_or(0) {
                            // 二重奏 also grants a promotion reward.
                            if self.push_reward_offer(seat, "command", None, None, None, None) {
                                self.mark_promotion_offer(seat);
                            }
                        }
                    }
                }
            }
            "onMerge" if ev["kind"] == "item" => {
                for p in buffs("promote_equip_extra_award") {
                    let ps = &mut self.players[seat];
                    bump(&mut ps.round, "command:equip", 1.);
                    if number(&ps.round["command:equip"]) > number(&p["n"]) {
                        continue;
                    }
                    let mut ids = vec![];
                    for _ in 0..int(&p["count"]).unwrap_or(0) {
                        if let Some(id) = self.roll_item_id(None, None, (level + 1).min(6), 6, &ids)
                        {
                            ids.push(id);
                        }
                    }
                    let label = self
                        .gd
                        .band(&band)
                        .and_then(crate::builtin_meta::band_offer_label)
                        .map(str::to_owned);
                    for _ in 0..int(&p["select_count"]).unwrap_or(0) {
                        self.push_item_offer(seat, &ids, &source, None, label.as_deref(), None);
                    }
                }
            }
            "onSold" => {
                for p in buffs("sell_char_swap_shop_char") {
                    let ps = &mut self.players[seat];
                    let Some(id) = ev["piece"]["id"].as_str() else {
                        continue;
                    };
                    if self.gd.is_golden(id) || ps.round.get("command:swap").is_some_and(truthy) {
                        continue;
                    }
                    let mut slots = slots_of(ps);
                    shuffle(&mut self.rng.meta, &mut slots);
                    slots.truncate(int(&p["count"]).unwrap_or(0).max(0) as usize);
                    if slots.is_empty() {
                        continue;
                    }
                    bump(&mut ps.round, "command:swap", 1.);
                    for i in slots {
                        if let Some(old) = self.players[seat].shop.slots[i]["id"]
                            .as_str()
                            .map(str::to_owned)
                        {
                            self.set_shop_slot(seat, i, "chess", Some(id), None, None);
                            self.acquire_chess(seat, &old, true, "command");
                        }
                    }
                    ev["gain"] = json!(0);
                }
            }
            _ => {}
        }
    }
}
