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
use serde_json::{Value, json};

pub(crate) struct CommandPlan {
    pub cooldown: Option<f64>,
    action: CommandAction,
}

enum CommandAction {
    Mark(Value),
    Discount(Value),
    Replace(usize, &'static str, String),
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

impl Match {
    fn mark_command(&mut self, seat: usize, mut data: Value) {
        data["id"] = json!(self.state.next_uid());
        data["round"] = json!(self.state.round);
        self.players[seat].command_marks.push(data);
    }

    pub(crate) fn command_plan(
        &mut self,
        seat: usize,
        skill: &Value,
        target: &Value,
    ) -> Option<CommandPlan> {
        let ps = &self.players[seat];
        let uid = target["uid"].as_u64();
        let piece = uid.and_then(|u| map_piece(ps, u)).cloned();
        let idx = target["slot"].as_u64().map(|i| i as usize);
        let slot = idx.and_then(|i| ps.shop.slots.get(i)).cloned();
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
                    self.roll_meta_chess(
                        seat,
                        6,
                        Some(self.gd.tier_of(slot.as_ref()?["id"].as_str()?)),
                        None,
                        None,
                    )?,
                ),
                "skill_copy_char_with_equip" => {
                    let p = piece.as_ref()?;
                    CommandAction::Copy(
                        p.id.clone(),
                        p.items.iter().flatten().map(|i| i.id.clone()).collect(),
                    )
                }
                "skill_act_bond_grow_garr_cnt" => {
                    let bonds: Vec<_> =
                        piece_bonds(&self.gd, ps, piece.as_ref()?, &self.state.rules)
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
                    let gold = n("mingold")
                        + (self.rng.meta.draw() * (n("maxgold") - n("mingold") + 1.)).floor();
                    cooldown = Some(gold);
                    CommandAction::Gold(gold)
                }
                "skill_trigger_garr_event" => CommandAction::Trigger(uid?, event()),
                "skill_garr_event_extra_exec" => {
                    CommandAction::Mark(json!({"uid":uid?,"event":event(),"count":p["count"]}))
                }
                "skill_transform_char_up_tier" => CommandAction::Transform(
                    uid?,
                    self.roll_meta_chess(
                        seat,
                        6,
                        Some((self.gd.tier_of(&piece.as_ref()?.id) + 1).min(6)),
                        None,
                        None,
                    )?,
                ),
                "skill_drop_hp_to_low_gain_coin" => {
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
                    shuffle(&mut self.rng.meta, &mut slots);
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
                    CommandAction::Sell(
                        uid?,
                        bonds,
                        f64::from(self.gd.tier_of(&piece.as_ref()?.id)),
                    )
                }
                "skill_refresh_shop_high_tier"
                | "skill_refresh_shop_bond_char"
                | "skill_refresh_shop_board_char" => {
                    let gd = self.gd.clone();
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
                        .filter_map(|_| self.roll_meta_chess(seat, max, tier, bond, filter))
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
                    let exclude = ps
                        .shop
                        .slots
                        .get(i)
                        .and_then(|s| s["id"].as_str())
                        .map(str::to_owned)
                        .into_iter()
                        .collect::<Vec<_>>();
                    CommandAction::Replace(
                        i,
                        "item",
                        self.roll_item_id(None, None, level, 6, &exclude)?,
                    )
                }
                "skill_mark_shop_equip_tag" => CommandAction::TagEquip(
                    idx?,
                    json!({"tag":p["tag"],"itemId":slot.as_ref()?["id"]}),
                ),
                "skill_layer_limit_grow_round" => {
                    CommandAction::Mark(json!({"uid":uid?, "layerCapBonus":self.state.round}))
                }
                "skill_remove_gain_bond_char" => {
                    let shop = truthy(&p["in_shop"]);
                    let old = if shop {
                        slot.as_ref()?["id"].as_str()?
                    } else {
                        &piece.as_ref()?.id
                    };
                    let new = self.roll_meta_chess(
                        seat,
                        self.gd.tier_of(old),
                        None,
                        p["bond"].as_str(),
                        None,
                    )?;
                    if shop {
                        CommandAction::Replace(idx?, "chess", new)
                    } else {
                        CommandAction::Transform(uid?, new)
                    }
                }
                "skill_gain_bond_char" => {
                    let ids: Vec<_> = (0..count)
                        .filter_map(|_| {
                            self.roll_meta_chess(seat, level, None, p["bond"].as_str(), None)
                        })
                        .collect();
                    if ids.is_empty() {
                        return None;
                    }
                    CommandAction::Gain(ids)
                }
                _ => continue,
            };
            return Some(CommandPlan { cooldown, action });
        }
        None
    }

    pub(crate) fn apply_command_plan(&mut self, seat: usize, plan: CommandPlan) {
        match plan.action {
            CommandAction::Mark(data) => self.mark_command(seat, data),
            CommandAction::Discount(data) => self.players[seat].command_discounts.push(data),
            CommandAction::Replace(i, kind, id) => {
                self.set_shop_slot(seat, i, kind, Some(&id), None, None);
            }
            CommandAction::Copy(id, items) => {
                let copy = self.acquire_chess(seat, &id, true, false, "command", false);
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
                        self.acquire_chess(seat, &id, true, false, "command", false);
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
                self.roll_shop(seat, false);
                for (i, id) in slots_of(&self.players[seat]).into_iter().zip(ids) {
                    self.set_shop_slot(seat, i, "chess", Some(&id), None, None);
                }
            }
            CommandAction::TagEquip(i, data) => {
                self.set_shop_slot(seat, i, "item", None, None, None);
                self.mark_command(seat, data);
            }
            CommandAction::Gain(ids) => {
                for id in ids {
                    self.acquire_chess(seat, &id, true, false, "command", false);
                }
            }
        }
    }

    pub(crate) fn command_passive(&mut self, seat: usize, hook: &str, ev: &mut Value) {
        let Some(s) = command_skill(&self.gd, &self.players[seat]).cloned() else {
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
                for p in buffs("gain_bond_cnt_shop_up_discount") {
                    let ps = &mut self.players[seat];
                    if matches(ps, &self.gd, &ev["piece"]["id"], &p["bond"]) {
                        let key = format!("command:discount:{level}");
                        bump(&mut ps.counters, &key, 1.);
                        if number(&ps.counters[&key]) == number(&p["count"]) {
                            ps.shop.upgrade_price = json!(
                                (number(&ps.shop.upgrade_price) - number(&p["value"])).max(0.)
                            );
                        }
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
                            // 二重奏 「获得1次额外的晋升奖励」: a promotion reward too.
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
                            self.acquire_chess(seat, &old, true, false, "command", false);
                        }
                    }
                    ev["gain"] = json!(0);
                }
            }
            _ => {}
        }
    }
}
