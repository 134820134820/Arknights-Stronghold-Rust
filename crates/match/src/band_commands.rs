use crate::{
    array, board,
    effects_meta::effect_is_live,
    entries,
    gamedata::GameData,
    match_state::{Match, Phase},
    number,
    player::{
        economy::{BAD_TARGET, NO_FUNDS, bump},
        placement::MoveResult,
    },
    player_state::{PieceKind, PlayerState},
    shuffle, truthy,
};
use serde_json::{Map, Value, json};

pub(crate) fn retain_surviving_chests(marks: &mut Vec<Value>, result: &Value) {
    marks.retain(|mark| {
        !array(&result["commandChests"])
            .iter()
            .any(|chest| !truthy(&chest["alive"]) && mark["id"] == chest["id"])
    });
}

pub fn params_of(buff: &Value) -> Map<String, Value> {
    entries(&buff["bb"])
        .chain(entries(&buff["bbStr"]))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

pub fn skill_rows(gd: &GameData) -> impl Iterator<Item = &Value> {
    entries(&gd.raw()["bands"]).flat_map(|(_, b)| array(&b["skills"]))
}

pub fn command_skill<'a>(gd: &'a GameData, ps: &PlayerState) -> Option<&'a Value> {
    let id = ps.command["currentEffectId"].as_str()?;
    gd.command_skill(id)
}

fn limit_counter(skill: &Value) -> Option<&'static str> {
    match skill["availType"].as_str() {
        Some("ALL_LIMIT") => Some("totalUsed"),
        Some("ROUND_RESET") => Some("used"),
        _ => None,
    }
}

pub fn command_bond_overrides(gd: &GameData, ps: &PlayerState) -> Map<String, Value> {
    let band = ps
        .band_id
        .as_deref()
        .and_then(|id| gd.band(id))
        .unwrap_or(&Value::Null);
    let skill = command_skill(gd, ps).unwrap_or(&Value::Null);
    array(&band["buffs"])
        .iter()
        .chain(array(&skill["buffs"]))
        .filter(|b| b["key"] == "auto_chess_effect_replace")
        .flat_map(params_of)
        .collect()
}

fn activate(ps: &mut PlayerState, skill: &Value, round: i32) {
    let id = skill["effectId"].as_str().unwrap();
    ps.command["currentEffectId"] = json!(id);
    let records = ps.command["records"].as_object_mut().unwrap();
    let state = records.entry(id).or_insert_with(
        || json!({"currentCost":skill["cost"],"used":0,"round":round,"readyRound":0,"totalUsed":0}),
    );
    if state["round"] != round {
        state["round"] = json!(round);
        state["used"] = json!(0);
    }
}

fn command_unlocked(skill: &Value, ps: &PlayerState, round: i32) -> bool {
    let unlock = array(&skill["unlockParam"]);
    let a = unlock.first().unwrap_or(&Value::Null);
    match skill["unlockType"].as_str() {
        Some("band_skill_load_by_round") => f64::from(round) >= number(a),
        Some("band_skill_load_by_shop_lv") => f64::from(ps.shop.level) >= number(a),
        Some("band_skill_load_by_coin_cost") => number(&ps.stats["gold"]) >= number(a),
        _ => false,
    }
}

impl Match {
    pub fn sync_command(&mut self, seat: usize) {
        let ps = &mut self.players[seat];
        let first = ps
            .band_id
            .as_deref()
            .and_then(|id| self.gd.band(id))
            .and_then(|b| array(&b["skills"]).first());
        let Some(first) = first else {
            ps.command = Value::Null;
            return;
        };
        let round = self.state.round;
        if ps.command.is_null() || ps.command["bandId"] != json!(ps.band_id) {
            ps.command =
                json!({"bandId":ps.band_id,"currentEffectId":null,"records":{},"swapped":false});
            activate(ps, first, round);
        }
        // Bounds malformed chains.
        for _ in 0..74 {
            let Some(skill) = command_skill(&self.gd, ps) else {
                break;
            };
            let Some(next) = skill["next"]
                .as_str()
                .and_then(|id| self.gd.command_skill(id))
            else {
                break;
            };
            if !command_unlocked(skill, ps, round) {
                break;
            }
            let old = ps.command["records"][skill["effectId"].as_str().unwrap()].clone();
            activate(ps, next, round);
            if old["round"] == round {
                ps.command["records"][next["effectId"].as_str().unwrap()]["used"] =
                    old["used"].clone();
            }
        }
    }

    pub fn keeps_funds(&self, seat: usize) -> bool {
        let ps = &self.players[seat];
        if ps.command.is_null() {
            ps.band_id
                .as_deref()
                .is_some_and(|id| self.gd.leftover_kept_bands().contains(&id))
        } else {
            command_skill(&self.gd, ps).is_some_and(|s| {
                array(&s["buffs"])
                    .iter()
                    .any(|b| b["key"] == "coin_carry_over")
            })
        }
    }

    pub fn begin_command_prep(&mut self, seat: usize) {
        self.sync_command(seat);
        let ps = &mut self.players[seat];
        let round = self.state.round;
        if let Some(records) = ps.command.get_mut("records").and_then(Value::as_object_mut) {
            for state in records.values_mut() {
                if state["round"] != round {
                    state["round"] = json!(round);
                    state["used"] = json!(0);
                }
            }
            ps.command_marks.retain(|m| effect_is_live(m, round));
        }
    }

    pub fn reconcile_command_chests(&mut self, seat: usize, result: &Value) {
        retain_surviving_chests(&mut self.players[seat].command_marks, result);
    }

    pub fn command_targets(&self, seat: usize, skill: &Value) -> Vec<Value> {
        let ps = &self.players[seat];
        let buffs = array(&skill["buffs"]);
        let has = |key: &str| buffs.iter().any(|b| b["key"] == key);
        match skill["targetType"].as_str() {
            Some("NO_TARGET") => vec![json!({})],
            Some("COMMON_CHESS") => {
                let normal = has("skill_upgrade_char")
                    || buffs.iter().any(|b| {
                        b["key"] == "skill_mark_char_inst_tag"
                            && params_of(b).get("cond").is_some_and(|v| v == "gold")
                    });
                let trigger = buffs
                    .iter()
                    .find(|b| {
                        b["key"] == "skill_trigger_garr_event"
                            || b["key"] == "skill_garr_event_extra_exec"
                    })
                    .and_then(|b| params_of(b).remove("event"));
                ps.board
                    .iter()
                    .map(|(_, p)| p)
                    .chain(ps.hand.iter().flatten())
                    .filter(|p| p.kind == PieceKind::Chess)
                    .filter(|p| {
                        !normal
                            || !self.gd.is_golden(&p.id) && self.gd.golden_id_of(&p.id).is_some()
                    })
                    .filter(|p| {
                        trigger.as_ref().is_none_or(|e| {
                            ps.chess(&self.gd, &p.id).is_some_and(|r| {
                                array(&r["garrisonIds"])
                                    .iter()
                                    .filter_map(|id| self.gd.garrison(id.as_str()?))
                                    .any(|g| g["eventType"] == *e)
                            })
                        })
                    })
                    .map(|p| json!({"uid":p.uid}))
                    .collect()
            }
            Some("SHOP_SLOT") => {
                let kind = if skill["targetFilterType"] == "EQUIP" {
                    "item"
                } else {
                    "chess"
                };
                ps.shop
                    .slots
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s["kind"] == kind && !truthy(&s["sold"]))
                    .filter(|(_, s)| {
                        !has("skill_mark_shop_equip_tag")
                            || s["id"]
                                .as_str()
                                .and_then(|id| self.gd.item(id))
                                .is_some_and(|r| {
                                    r["itemType"] == "EQUIP"
                                        && match r["kind"].as_str() {
                                            Some("consume_on_equip") => false,
                                            Some("consume_on_equip_or_delayed") => {
                                                !truthy(&r["isGolden"])
                                            }
                                            _ => true,
                                        }
                                })
                    })
                    .map(|(i, _)| json!({"slot":i}))
                    .collect()
            }
            Some("MAP_TILE") => {
                let Some(stage) = self
                    .state
                    .stage_id
                    .as_deref()
                    .and_then(|id| self.gd.stage(id))
                else {
                    return vec![];
                };
                let field = self.state.deploy_field_of(ps);
                let deploy = self.deploy_map_for(ps, None);
                let [r0, r1, c0, c1] = board::FIELD;
                let mut out = vec![];
                for row in r0..=r1 {
                    for col in c0..=c1 {
                        let tile = board::stage_tile(stage, board::field_tile(field, (row, col)));
                        // Exclude route entrances and exits before
                        // applying the skill's tile selection rule.
                        if tile["passable"] != "ALL"
                            || matches!(tile["tileKey"].as_str(), Some("tile_start" | "tile_end"))
                        {
                            continue;
                        }
                        if skill["targetFilterType"] == "PASSABLE_AND_BUILDABLE"
                            && (!deploy.iter().any(|(at, _)| *at == (row, col))
                                || ps
                                    .board
                                    .iter()
                                    .any(|(k, _)| *k == board::tile_key((row, col))))
                        {
                            continue;
                        }
                        if ps.command_marks.iter().any(|m| {
                            m["row"] == row
                                && m["col"] == col
                                && effect_is_live(m, self.state.round)
                        }) {
                            continue;
                        }
                        out.push(json!({"row":row,"col":col}));
                    }
                }
                out
            }
            _ => vec![],
        }
    }

    /// Restore the uses already spent from the number of uses left.
    pub fn restore_command_counter(&mut self, seat: usize, left: f64) -> Result<(), String> {
        let ps = &mut self.players[seat];
        let skill = command_skill(&self.gd, ps).ok_or("no command for counter")?;
        let key = limit_counter(skill).ok_or("command has no use counter")?;
        let limit = number(&skill["availCount"]);
        if left.fract() != 0. || left < 0. || left > limit {
            return Err("invalid remaining command uses".into());
        }
        let id = skill["effectId"].as_str().ok_or("missing command ID")?;
        let record = &mut ps.command["records"][id];
        if key == "used" {
            record["round"] = json!(self.state.round);
        }
        record[key] = json!(limit - left);
        Ok(())
    }

    pub fn command_view(&self, seat: usize) -> Value {
        let ps = &self.players[seat];
        let Some(s) = command_skill(&self.gd, ps) else {
            return Value::Null;
        };
        let id = s["effectId"].as_str().unwrap();
        let st = &ps.command["records"][id];
        let uses_left = limit_counter(s).map(|key| {
            let used = if key == "used" && st["round"] != self.state.round {
                0.
            } else {
                number(&st[key])
            };
            (number(&s["availCount"]) - used).max(0.)
        });
        let cooldown = (number(&st["readyRound"]) - f64::from(self.state.round)).max(0.);
        let reason = if s["type"] == "NONE" {
            Some("locked")
        } else if s["type"] != "ACTIVE" {
            Some("passive")
        } else if cooldown > 0. {
            Some("cooldown")
        } else if uses_left == Some(0.) {
            Some("exhausted")
        } else if truthy(&s["unusableAtSpecialRecruit"]) && !ps.offers.is_empty() {
            Some("specialRecruit")
        } else if ps.funds < number(&st["currentCost"]) {
            Some("funds")
        } else {
            None
        };
        let band = self.gd.command_band(id).unwrap_or(&Value::Null);
        let targets = if s["type"] == "ACTIVE" {
            self.command_targets(seat, s)
        } else {
            vec![]
        };
        json!({"effectId":id,"bandId":band["bandId"],"iconId":band["iconId"],"type":s["type"],"baseCost":s["cost"],
            "currentCost":st["currentCost"],"availType":s["availType"],"usesLeft":uses_left,"cooldown":cooldown,
            "reason":reason,"usable":reason.is_none() && self.gate(seat).is_ok(),"unlockType":s["unlockType"],"unlockParam":s["unlockParam"],
            "next":s["next"],"targetType":s["targetType"],"targetFilterType":s["targetFilterType"],"targetTip":s["targetTip"],
            "desc":s["desc"],"descRaw":s["descRaw"],"targets":targets})
    }

    pub fn use_command(&mut self, seat: usize, id: &str, target: &Value) -> MoveResult {
        self.gate(seat)?;
        self.sync_command(seat);
        let skill = command_skill(&self.gd, &self.players[seat])
            .filter(|s| s["effectId"] == id)
            .cloned()
            .ok_or(BAD_TARGET)?;
        let view = self.command_view(seat);
        if !view["reason"].is_null() {
            return Err(if view["reason"] == "funds" {
                NO_FUNDS
            } else {
                BAD_TARGET
            });
        }
        if !array(&view["targets"]).contains(target) {
            return Err(BAD_TARGET);
        }
        let plan = self
            .draw_meta(|m, rng| m.command_plan(rng, seat, &skill, target))
            .ok_or(BAD_TARGET)?;
        let ps = &mut self.players[seat];
        let cost = number(&ps.command["records"][id]["currentCost"]);
        ps.spend(cost);
        let record = ps.command["records"][id].as_object_mut().unwrap();
        bump(record, "used", 1.);
        bump(record, "totalUsed", 1.);
        if skill["availType"] == "COOLDOWN" {
            record.insert(
                "readyRound".into(),
                json!(
                    f64::from(self.state.round)
                        + plan
                            .cooldown
                            .unwrap_or_else(|| number(&skill["availCount"]))
                ),
            );
        }
        for b in array(&skill["buffs"]) {
            match b["key"].as_str() {
                Some("skill_cost_round_grow_reset_on_use" | "skill_cost_reduce_on_buy_bond") => {
                    record.insert("currentCost".into(), skill["cost"].clone());
                }
                Some("skill_cost_grow_per_use") => {
                    bump(record, "currentCost", number(&b["bb"]["count"]))
                }
                _ => {}
            }
        }
        self.apply_command_plan(seat, plan);
        self.sync_command(seat);
        self.recompute_player(seat);
        Ok(())
    }

    fn draft_skill<'a>(&self, seat: usize, rows: &'a [Value]) -> Option<&'a Value> {
        let ps = &self.players[seat];
        let round = self.state.round;
        let current_id = &ps.command["currentEffectId"];
        let mut skill = rows.first()?;
        if rows.iter().any(|row| &row["effectId"] == current_id) {
            return None;
        }
        for step in 0..rows.len() {
            let Some(next_id) = skill["next"].as_str() else {
                break;
            };
            let Some(next) = rows.iter().find(|row| row["effectId"] == next_id) else {
                break;
            };
            // In the replacement draft, Quintus's empty opening gate is skipped.
            let skips_round_gate = step == 0
                && skill["type"] == "NONE"
                && skill["unlockType"] == "band_skill_load_by_round"
                && array(&skill["buffs"]).is_empty()
                && next["type"] == "ACTIVE"
                && array(&next["buffs"])
                    .iter()
                    .any(|b| b["key"] == "skill_transform_char_up_tier");
            if !skips_round_gate && !command_unlocked(skill, ps, round) {
                break;
            }
            skill = next;
        }

        let buffs = array(&skill["buffs"]);
        match skill["type"].as_str() {
            Some("ACTIVE") => {}
            Some("PASSIVE") if !buffs.is_empty() => {}
            _ => return None,
        }
        if buffs
            .iter()
            .any(|b| b["key"] == "gain_band_skill_from_pool_in_prep")
        {
            return None;
        }

        let replaces_bond = buffs
            .iter()
            .any(|b| b["key"] == "auto_chess_effect_replace");
        let mut effects = buffs
            .iter()
            .filter(|b| b["key"] != "auto_chess_effect_replace")
            .peekable();
        if replaces_bond {
            return (effects.peek().is_some()
                && effects.all(|b| {
                    b["key"] == "skill_gain_bond_char"
                        && params_of(b)
                            .get("bond")
                            .and_then(Value::as_str)
                            .is_some_and(|id| self.bond_playable(id))
                }))
            .then_some(skill);
        }

        let prep_started = matches!(
            self.state.phase,
            Phase::Prep
                | Phase::Combat
                | Phase::Unite
                | Phase::Settle
                | Phase::FinalAssault
                | Phase::HiddenCore
                | Phase::Result
        );
        if !buffs.is_empty()
            && buffs.iter().all(|b| {
                b["key"] == "preparation_start_gain_chess_from_round"
                    && params_of(b)
                        .get("round")
                        .and_then(crate::int)
                        .is_some_and(|grant| grant < round || (grant == round && prep_started))
            })
        {
            return None;
        }
        Some(skill)
    }

    pub fn open_skill_change_draft(&mut self, seat: usize, choice_id: &str) -> bool {
        let n = match choice_id {
            "skill_change_1" => 3,
            "skill_change_2" => 2,
            _ => return false,
        };
        self.sync_command(seat);
        if self.players[seat].command.is_null() {
            return false;
        }
        let mode_id = self.gd.mode_id();
        let mut cards: Vec<_> = entries(&self.gd.raw()["bands"])
            .filter(|(_, band)| {
                !array(&band["inactiveModeIds"])
                    .iter()
                    .any(|m| m.as_str() == Some(mode_id))
            })
            .filter_map(|(_, band)| self.draft_skill(seat, array(&band["skills"])))
            .map(|skill| skill["effectId"].clone())
            .collect();
        shuffle(&mut self.rng.meta, &mut cards);
        cards.truncate(n);
        if cards.is_empty() {
            return false;
        }
        self.players[seat].command_drafts.push(json!({"id":format!("command.{}",self.state.next_uid()),"choiceId":choice_id,"cards":cards}));
        true
    }

    pub(crate) fn pick_command_draft(&mut self, seat: usize, id: &str, idx: usize) -> MoveResult {
        self.gate(seat)?;
        let ps = &mut self.players[seat];
        let draft = ps
            .command_drafts
            .first()
            .filter(|d| d["id"] == id)
            .ok_or(BAD_TARGET)?;
        let effect = array(&draft["cards"])
            .get(idx)
            .and_then(Value::as_str)
            .ok_or(BAD_TARGET)?;
        let skill = entries(&self.gd.raw()["bands"])
            .map(|(_, band)| array(&band["skills"]))
            .find_map(|rows| rows.iter().find(|row| row["effectId"] == effect))
            .ok_or(BAD_TARGET)?;
        // Preserve per-effectId records (ALL_LIMIT totalUsed, currentCost, readyRound) across command swaps;
        // `activate` resets per-round `used` when entering a new round.
        activate(ps, skill, self.state.round);
        ps.command["swapped"] = json!(true);
        ps.command_drafts.remove(0);
        self.sync_command(seat);
        Ok(())
    }

    pub fn command_draft_view(&self, seat: usize) -> Value {
        let Some(draft) = self.players[seat].command_drafts.first() else {
            return Value::Null;
        };
        let mut out = draft.clone();
        out["cards"] = json!(array(&draft["cards"]).iter().filter_map(|id| {
            let s = skill_rows(&self.gd).find(|s| s["effectId"] == *id)?;
            Some(json!({"effectId":id,"desc":s["desc"],"descRaw":s["descRaw"],"cost":s["cost"]}))
        }).collect::<Vec<_>>());
        out
    }

    pub(crate) fn map_commands(&self) -> Vec<Value> {
        let mut sources: Vec<_> = self
            .alive_players()
            .filter_map(|ps| {
                let skill = command_skill(&self.gd, ps)?;
                let id = skill["effectId"].as_str()?;
                let effect = self.gd.effect(id)?;
                if !array(&effect["buffs"])
                    .iter()
                    .any(simcore_model::effect_content::is_map_grant)
                {
                    return None;
                }
                let golden = ps
                    .board
                    .iter()
                    .filter(|(_, piece)| {
                        piece.kind == PieceKind::Chess && self.gd.is_golden(&piece.id)
                    })
                    .count();
                Some((
                    ps.seat,
                    json!({"seat":ps.seat,"bandId":ps.band_id,"effectId":id,"goldenChess":golden}),
                ))
            })
            .collect();
        sources.sort_by_key(|(seat, _)| *seat);
        sources.into_iter().map(|(_, source)| source).collect()
    }

    pub fn command_battle_input(&self, seat: usize, units: &mut [Value]) -> Map<String, Value> {
        let ps = &self.players[seat];
        let Some(skill) = command_skill(&self.gd, ps) else {
            let mut input = Map::new();
            if let Some(id) = ps.command["currentEffectId"]
                .as_str()
                .filter(|id| !id.is_empty())
            {
                input.insert("commandEffectId".into(), json!(id));
            }
            return input;
        };
        let marks: Vec<_> = ps
            .command_marks
            .iter()
            .filter(|m| effect_is_live(m, self.state.round))
            .collect();
        let mut reserves = vec![];
        for mark in &marks {
            let idx = mark["uid"]
                .as_u64()
                .and_then(|uid| units.iter().position(|u| u["uid"] == uid));
            if let Some(i) = idx.filter(|_| truthy(&mark["layerCapBonus"])) {
                units[i]["commandLayerCapBonus"] = json!(
                    number(&units[i]["commandLayerCapBonus"]) + number(&mark["layerCapBonus"])
                );
            }
            let effect = mark["tag"]
                .as_str()
                .and_then(|id| self.gd.effect(id))
                .unwrap_or(&Value::Null);
            for b in array(&effect["buffs"]) {
                if b["key"] == "auto_chess_battle_chess_upgrade"
                    && let Some(i) = idx
                {
                    let u = &mut units[i];
                    if let Some(golden) = u["chessId"]
                        .as_str()
                        .and_then(|id| self.gd.golden_id_of(id))
                        .map(|id| id.into_owned())
                    {
                        u["chessId"] = json!(golden);
                        let lo = ps.loadout_for(
                            &self.gd,
                            ps.chess(&self.gd, &golden).unwrap_or(&Value::Null),
                        );
                        u["skillIndex"] = lo["skillIndex"].clone();
                        u["moduleId"] = lo["moduleId"].clone();
                    }
                }
                if b["key"] == "auto_chess_battle_give_all_equip" && mark["itemId"].is_string() {
                    for u in units.iter_mut().filter(|u| u["kind"] == "chess") {
                        let cap = self
                            .gd
                            .equip_slots(u["chessId"].as_str().unwrap_or_default())
                            as usize;
                        if let Some(items) = u["items"].as_array_mut().filter(|v| v.len() < cap) {
                            items.push(mark["itemId"].clone());
                        }
                    }
                }
                if b["bbStr"]["key"] == "act3autochess_band22_buff"
                    && let Some(i) = idx
                {
                    let u = &units[i];
                    let (row, col) = (
                        crate::int(&u["row"]).unwrap_or_default(),
                        crate::int(&u["col"]).unwrap_or_default(),
                    );
                    let map = self.deploy_map_for(ps, None);
                    if let Some(p) = ps.hand.iter().rev().flatten().find(|p| {
                        p.kind == PieceKind::Chess
                            && ps.legal(&self.gd, &map, self.state.round, p, (row, col), None)
                    }) {
                        let mut reserve = crate::battle_input::chess_input(self, ps, p);
                        reserve
                            .as_object_mut()
                            .unwrap()
                            .shift_remove("itemProgress");
                        reserve["row"] = json!(row);
                        reserve["col"] = json!(col);
                        reserve["dir"] = u["dir"].clone();
                        reserve["commandReserveFor"] = u["uid"].clone();
                        if reserve.get("diy").is_some() || reserve.get("standIn").is_some() {
                            let lo = ps.loadout_for(
                                &self.gd,
                                ps.chess(&self.gd, &p.id).unwrap_or(&Value::Null),
                            );
                            reserve["skillIndex"] = lo["skillIndex"].clone();
                            reserve["moduleId"] = lo["moduleId"].clone();
                        }
                        reserves.push(reserve);
                    }
                }
            }
        }
        json!({"commandEffectId":skill["effectId"],"commandMarks":marks,"commandReserves":reserves,
            "bondEffectOverrides":command_bond_overrides(&self.gd,ps)})
        .as_object_mut()
        .map(std::mem::take)
        .unwrap()
    }
}
