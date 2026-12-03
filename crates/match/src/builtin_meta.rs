use crate::{
    array,
    bonds_meta::piece_bonds,
    effects_meta::{EffectSource, garrison_hook, price_delta},
    gamedata::{GameData, item_key},
    int, map_piece,
    match_state::Match,
    number, pick,
    player::{acquire::ItemGain, economy::bump},
    player_state::{Piece, PieceKind},
    truthy,
};
use serde_json::{Value, json};

pub(crate) fn is_mutation_cell(gd: &GameData, id: &str) -> bool {
    id.starts_with("chess_item_")
        && gd
            .item(id)
            .is_some_and(|r| r["effectRef"].is_null() && r["effectId"] == "eff_acarm072")
}

const ITEM_KEYS: &[&str] = &[
    "equip_destory_gain_random_coin",
    "use_equip_reward_char_chess_bond_layer",
    "use_equip_reward_random_char_chess_in_shop",
    "gain_coin_when_round_start",
    "use_equip_reward_char_chess_with_same_bond",
    "use_equip_gain_coin_when_next_round_start",
    "equip_destory_deployment_cnt_change",
    "use_equip_upgrade_char",
    "equip_round_start_upgrade_char",
    "use_equip_reward_char_chess",
    "use_equip_reward_special_goods_char_chess",
    "use_equip_recruit_new_char_and_give_char_to_player_most_bond",
    "sell_char_count_gain_equip_owner_bond",
    "sell_char_count_gain_equip_owner_original",
    "use_equip_give_char_to_player_most_bond",
    "use_equip_add_goods_rule_with_refresh_shop",
    "char_chess_transformation_equip",
    "trap_copy_front_char",
    "trap_create_self_choice",
    "use_equip_reward_same_tier",
    "equip_use_deploy",
    "use_equip_spe_goods_first_bond",
    "equip_tier_recr_gift",
    "use_equip_next_gold",
    "equip_destory_first_bond_char",
    "use_equip_take_shop",
    "use_equip_bond_layer",
    "prep_end_act_bond",
    "equip_destory_gain_coin",
    "use_equip_spe_goods_equip",
    "equip_destory_skill_pool",
    "equip_use_main_bond",
];

pub(crate) fn item_handler_keys<'a>(gd: &'a GameData, id: &str) -> Vec<&'a str> {
    let key = item_key(
        gd.item(id)
            .and_then(|r| r["effectRef"].as_str())
            .unwrap_or(id),
    );
    let family = [format!("{key}_a"), format!("{key}_b"), key.to_owned()];
    let mut keys = Vec::new();
    for r in family.iter().filter_map(|id| gd.item(id)) {
        for key in array(&r["buffs"])
            .iter()
            .filter_map(|b| b["key"].as_str())
            .filter(|k| ITEM_KEYS.contains(k))
        {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    if keys.len() > 1 {
        let r = gd.item(id).unwrap_or(&Value::Null);
        keys.retain(|key| array(&r["buffs"]).iter().any(|b| b["key"] == *key));
    }
    keys
}

pub(crate) fn has_item_handler(gd: &GameData, id: &str) -> bool {
    !item_handler_keys(gd, id).is_empty()
}

pub(crate) fn art_bounties<'a>(gd: &'a GameData, rec: &Value) -> impl Iterator<Item = &'a Value> {
    let perfect = rec["desc"].as_str().is_some_and(|s| s.contains("完美"));
    array(&gd.choices()["cards"]["bounty"])
        .iter()
        .filter(move |c| {
            number(&c["tier"]) <= 2.
                && c["payout"] == if perfect { "perfect" } else { "kill" }
                && c["enemyKey"]
                    .as_str()
                    .is_some_and(|id| gd.enemy(id).is_some() && !gd.inactive_enemies.contains(id))
        })
}

fn error(ev: &mut Value, detail: &str) {
    ev["error"] = json!("BAD_TARGET");
    ev["detail"] = json!(detail);
}

fn roll_same_bond(
    m: &mut Match,
    seat: usize,
    bonds: &[String],
    level: i32,
    exclude: &[String],
) -> Option<String> {
    let gd = m.gd.clone();
    let diy = m.players[seat].diy_records.clone();
    m.roll_meta_chess(
        seat,
        level,
        None,
        None,
        Some(&|id| {
            !exclude.iter().any(|k| k == id)
                && diy.get(id).or_else(|| gd.chess(id)).is_some_and(|c| {
                    array(&c["bonds"])
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|b| bonds.iter().any(|id| id == b))
                })
        }),
    )
}

fn most_bond_mate(m: &mut Match, seat: usize, bonds: &[String], min_count: i32) -> Option<usize> {
    let scores: Vec<_> = m
        .players
        .iter()
        .enumerate()
        .filter(|(i, p)| *i != seat && p.alive)
        .map(|(i, p)| {
            (
                i,
                bonds
                    .iter()
                    .filter_map(|b| p.bonds.get(b))
                    .map(|b| b.count)
                    .sum::<i32>(),
            )
        })
        .collect();
    let best = scores
        .iter()
        .map(|(_, n)| *n)
        .max()
        .filter(|&n| n >= min_count)?;
    let targets: Vec<_> = scores
        .into_iter()
        .filter(|(_, n)| *n == best)
        .map(|(i, _)| i)
        .collect();
    pick(&mut m.rng.meta, &targets).copied()
}

fn grant_item(m: &mut Match, seat: usize, id: &str, source: &str) -> Option<u64> {
    if !m.players[seat].alive {
        return None;
    }
    m.acquire_item(
        seat,
        id,
        ItemGain {
            source,
            ..Default::default()
        },
    )
}

fn item_event(
    m: &mut Match,
    seat: usize,
    hook: &str,
    piece: &Piece,
    holder: Option<&Piece>,
    ev: &mut Value,
) -> bool {
    let gd = m.gd.clone();
    let rec = gd.item(&piece.id).unwrap_or(&Value::Null);
    let params = &rec["params"];
    let default = |k: &str, d: i32| params[k].as_f64().map_or(d, |v| v.trunc() as i32);
    let count = |d| default("count", d);
    let target_uid = ev["target"]["uid"].as_u64().unwrap_or(0);
    let bonds_of = |m: &Match, p: &Piece| piece_bonds(&gd, &m.players[seat], p, &m.state.rules);
    let source = m.item_handler_key(&piece.id);
    let label = rec["name"].as_str();
    let mut matched = false;
    for key in item_handler_keys(&gd, &piece.id) {
        let level = m.players[seat].shop.level;
        match (key,hook) {
            ("equip_destory_gain_random_coin","onEquip") => {
                let lo = default("min",1);
                let hi = default("max",lo).max(lo);
                let n = lo + (m.rng.meta.draw()*f64::from(hi-lo+1)).floor() as i32;
                m.players[seat].add_funds(f64::from(n));
            }
            ("use_equip_reward_char_chess_bond_layer"|"use_equip_bond_layer","onEquip") => if let Some(p) = holder {
                for b in bonds_of(m,p) { m.add_layers(seat,&b,f64::from(default("layer",3)),false,"item"); }
            },
            ("use_equip_reward_random_char_chess_in_shop"|"use_equip_take_shop","onEquip") => {
                // 「随机获取当前调度中心内的N名干员（调度中心中对应干员消失）」: the slot empties when its operator is gained;
                // one that cannot be gained (no copy left) stays and another slot is drawn.
                let mut tried = std::collections::BTreeSet::new();
                let mut gained = 0;
                while gained < count(1).max(1) {
                    let slots: Vec<_> = m.players[seat].shop.slots.iter().enumerate().filter(|(i,s)| s["kind"] == "chess" && !truthy(&s["sold"]) && !tried.contains(i)).map(|(i,_)| i).collect();
                    let Some(&i) = pick(&mut m.rng.meta,&slots) else { break; };
                    let id = m.players[seat].shop.slots[i]["id"].as_str().unwrap().to_owned();
                    if m.grant_chess(seat,&id,&source,false,true).is_some() {
                        m.set_shop_slot(seat,i,"chess",None,None,None);
                        gained += 1;
                    } else {
                        tried.insert(i);
                    }
                }
            }
            ("gain_coin_when_round_start","onEquip") => m.players[seat].effects.push(json!({"id":format!("doll:{}",piece.uid),"key":"effect:builtin_round_coin",
                "name":rec["name"].as_str().unwrap_or("精打细算玩偶"),"desc":rec["desc"].as_str().unwrap_or_default(),"iconKind":"item",
                "iconId":rec["iconId"].as_str().filter(|s| !s.is_empty()).unwrap_or(&piece.id),"battle":false,"params":{"count":count(1)}})),
            ("use_equip_reward_char_chess_with_same_bond","onEquip") => if let Some(p) = holder {
                let bonds = bonds_of(m,p);
                for _ in 0..count(1).max(1) { if let Some(id) = roll_same_bond(m,seat,&bonds,level,&[]) { m.grant_chess(seat,&id,&source,false,true); } }
            },
            ("use_equip_gain_coin_when_next_round_start"|"use_equip_next_gold","onEquip") => m.players[seat].pending_funds += f64::from(count(2).max(0)),
            ("equip_destory_deployment_cnt_change"|"equip_use_deploy","onEquip") => {
                let ps = &mut m.players[seat];
                let n = count(9);
                if n > ps.deploy_cap_min { ps.deploy_cap_min = n.min(12); }
            }
            ("use_equip_upgrade_char"|"equip_round_start_upgrade_char","onEquip") => {
                if holder.is_some_and(|p| gd.is_golden(&p.id)) { error(ev,"already elite"); }
                else if key == "equip_round_start_upgrade_char" { ev["keep"] = json!(true); }
                else { m.promote(seat,target_uid); }
            }
            ("equip_round_start_upgrade_char","onRoundStart") => if let Some(p) = holder { m.destroy_piece(seat,piece.uid); m.promote(seat,p.uid); },
            ("use_equip_reward_char_chess"|"use_equip_reward_same_tier","onEquip") => if let Some(p) = holder {
                let base = gd.base_id_of(&p.id);
                let id = if m.players[seat].all_chess().iter().filter(|q| !gd.is_golden(&q.id) && gd.base_id_of(&q.id) == base).count() >= 2 { Some(base.into_owned()) }
                    else if key == "use_equip_reward_same_tier" {
                        m.roll_meta_chess_options(seat,6,Some(gd.tier_of(&p.id)),None,None,true,&[])
                    } else {
                        let bonds = bonds_of(m,p);
                        let ps = &m.players[seat];
                        let ids: Vec<_> = gd.visible_chess.iter().chain(ps.diy_records.keys()).filter(|id| ps.chess(&gd,id).is_some_and(|r| array(&r["bonds"]).iter().filter_map(Value::as_str).any(|id| bonds.iter().any(|b| b == id)))).cloned().collect();
                        m.roll_meta_chess_options(seat,6,None,None,Some(&|id| ids.iter().any(|s| s == id)),true,&[])
                    };
                if let Some(id) = id { m.grant_chess(seat,&id,&source,false,false); }
            },
            ("use_equip_reward_special_goods_char_chess"|"use_equip_spe_goods_first_bond","onEquip") => if let Some(p) = holder {
                let mut bonds = bonds_of(m,p);
                let (n,picks) = if key == "use_equip_spe_goods_first_bond" {
                    bonds.truncate(1);
                    (default("option_count",3),Some(default("select_count",1).max(1)))
                } else { (default("refresh_cnt",3),None) };
                let mut ids = vec![];
                for _ in 0..n.max(1) {
                    if let Some(id) = roll_same_bond(m,seat,&bonds,level,&ids) { ids.push(id); }
                }
                m.push_reward_offer(seat,"item",None,Some(&ids),label,picks);
            },
            ("use_equip_recruit_new_char_and_give_char_to_player_most_bond"|"equip_tier_recr_gift"|"use_equip_give_char_to_player_most_bond","onEquip") => if let Some(p) = holder {
                if m.players[seat].chess(&gd,&p.id).is_some_and(|r| r["isDiy"] == true || r["diyFor"].is_string()) {
                    error(ev,"diy");
                } else {
                    let direct = key == "use_equip_give_char_to_player_most_bond";
                    let bonds = bonds_of(m,p);
                    let mut to = direct.then(|| most_bond_mate(m,seat,&bonds,1)).flatten();
                    m.destroy_piece(seat,p.uid);
                    if !direct {
                        let tier = gd.tier_of(&p.id);
                        let mut ids = vec![];
                        for _ in 0..default("refresh_cnt",2).max(1) {
                            if let Some(id) = (1..=tier).rev().find_map(|t| m.roll_meta_chess(seat,6,Some(t),None,Some(&|x| !ids.iter().any(|id| id == x)))) { ids.push(id); }
                        }
                        let picks = (key == "equip_tier_recr_gift").then(|| default("choice_cnt",1).max(1));
                        m.push_reward_offer(seat,"item",Some(tier),Some(&ids),label,picks);
                        to = most_bond_mate(m,seat,&bonds,0);
                    }
                    if let Some(to) = to {
                        let to_id = m.players[to].player_id.clone();
                        m.players[seat].effects.push(json!({"id":format!("gift:{}",piece.uid),"key":"effect:builtin_gift","hidden":true,"battle":false,"iconKind":"choice",
                            "params":{"toPlayerId":to_id,"chessId":p.id,"bonds":bonds}}));
                    } else if direct { m.grant_chess(seat,&p.id,&source,false,true); }
                }
            },
            ("sell_char_count_gain_equip_owner_bond"|"sell_char_count_gain_equip_owner_original","onSold") => if let Some(holder) = holder {
                let k = format!("pack:{}",piece.uid);
                let counters = &mut m.players[seat].counters;
                bump(counters,&k,1.);
                if number(&counters[&k]) >= f64::from(count(8).max(1)) {
                    counters.insert(k,json!(0));
                    let id = if key == "sell_char_count_gain_equip_owner_original" { Some(gd.base_id_of(&holder.id).into_owned()) }
                        else { roll_same_bond(m,seat,&bonds_of(m,holder),level,&[]) };
                    if let Some(id) = id { m.grant_chess(seat,&id,&source,false,true); }
                }
            },
            ("use_equip_add_goods_rule_with_refresh_shop","onEquip") => if let Some(p) = holder {
                let bonds = bonds_of(m,p);
                for i in 0..m.players[seat].shop.slots.len() {
                    let id = roll_same_bond(m,seat,&bonds,level,&[]);
                    m.set_shop_slot(seat,i,"chess",id.as_deref(),None,None);
                }
            },
            ("char_chess_transformation_equip","onBattleResult") => if let Some(p) = holder {
                let tier = (gd.tier_of(&p.id)+1).min(6);
                if let Some(id) = m.roll_meta_chess(seat,6,Some(tier),None,None) { m.transform_chess(seat,p.uid,&gd.base_id_of(&id)); }
            },
            ("trap_copy_front_char","onArt") => {
                if let Some(p) = array(&ev["targets"]).iter().find(|p| p["kind"] == "chess").cloned() {
                    if let Some(copy) = m.grant_chess(seat,p["id"].as_str().unwrap_or_default(),&source,false,false) {
                        for item in array(&p["items"]) {
                            if let Some(item) = item["id"].as_str().and_then(|id| grant_item(m,seat,id,&source)) { m.equip_direct(seat,item,copy); }
                        }
                    } else { ev["error"] = json!("HAND_FULL"); }
                } else { error(ev,"no operator in range"); }
            }
            ("trap_create_self_choice","onArt") => {
                let cards:Vec<_>=art_bounties(&gd,rec).collect();
                if let Some(&c) = pick(&mut m.rng.meta,&cards) { m.add_bounty(seat,c); } else { error(ev,"no bounty available"); }
            }
            ("equip_destory_first_bond_char","onEquip") => if let Some(p) = holder {
                if let Some(first) = bonds_of(m,p).first() {
                    for _ in 0..count(1).max(1) {
                        if let Some(id) = m.roll_meta_chess_options(seat,level,None,Some(first),None,false,&[&gd.base_id_of(&p.id)]) {
                            m.grant_chess(seat,&id,&source,false,true);
                        }
                    }
                }
            },
            ("prep_end_act_bond","onPrepEnd") => if let Some(p) = holder {
                for b in bonds_of(m,p) { m.add_layers(seat,&b,f64::from(count(1).max(1)),true,"item"); }
            },
            ("equip_destory_gain_coin","onEquip") => {
                let ps = &mut m.players[seat];
                let grown = ps.counters.get(&format!("passbook:{}",piece.uid)).map_or(0.,number);
                ps.add_funds((f64::from(default("value",0))+grown).max(0.));
            }
            ("use_equip_spe_goods_equip","onEquip") => {
                let mut ids = vec![];
                for _ in 0..default("option_count",3).max(1) {
                    let list: Vec<_> = (1..=level.max(1)).flat_map(|t| gd.shop_items_by_tier.get(&t).into_iter().flatten()).filter(|id| !ids.contains(id)).collect();
                    if let Some(id) = pick(&mut m.rng.meta,&list) { ids.push(*id); }
                }
                let ids: Vec<_> = ids.into_iter().cloned().collect();
                m.push_item_offer(seat,&ids,"item",None,label,Some(default("select_count",1).max(1)));
            }
            ("equip_destory_skill_pool","onEquip") => {
                m.open_skill_change_draft(seat,params["choice_event"].as_str().filter(|s| !s.is_empty()).unwrap_or("skill_change_1"));
            }
            ("equip_use_main_bond","onEquip") => if let Some(p) = holder {
                let bonds = bonds_of(m,p);
                let cap = int(&gd.shop_slots(level)["chess"]).unwrap_or(0).max(0) as usize;
                let mut used = Vec::new();
                for i in 0..m.players[seat].shop.slots.len() {
                    if i >= cap {
                        let id = m.roll_item_id(None,None,level,6,&[]);
                        m.set_shop_slot(seat,i,"item",id.as_deref(),None,None);
                    } else {
                        let id = {
                            let fresh = |id: &str| !used.iter().any(|k| k == id);
                            bonds.first().and_then(|b| m.roll_meta_chess(seat,level,None,Some(b),Some(&fresh)))
                                .or_else(|| m.roll_meta_chess(seat,level,None,None,Some(&fresh)))
                                .or_else(|| m.roll_meta_chess(seat,level,None,None,None))
                        };
                        m.set_shop_slot(seat,i,"chess",id.as_deref(),None,None);
                        used.extend(id);
                    }
                }
            },
            _ => continue,
        }
        matched = true;
    }
    matched
}

pub(crate) fn globals(m: &mut Match, seat: usize, hook: &str, ev: &mut Value) {
    if hook == "onBattleStart" {
        content_info(m, seat, ev);
        crate::ducklord::duck_global(m, seat, ev);
    }
    if hook == "onPrepEnd" {
        set_counter(
            m,
            seat,
            "bondaddon:prepEndedRound",
            f64::from(m.state.round),
        );
    }
    if hook != "onRoundStart" {
        return;
    }
    let ps = &mut m.players[seat];
    let counters = &mut ps.counters;
    for p in ps
        .hand
        .iter()
        .chain(&ps.temp)
        .flatten()
        .filter(|p| p.kind == PieceKind::Item)
    {
        let Some(r) = m.gd.item(&p.id).filter(|r| {
            array(&r["buffs"])
                .iter()
                .any(|b| b["key"] == "equip_destory_gain_coin")
        }) else {
            continue;
        };
        let delta = r["params"]["delta"].as_f64().unwrap_or(1.).trunc();
        let n = r["params"]["n"].as_f64().unwrap_or(1.).trunc().max(1.);
        if delta * n != 0. {
            bump(counters, &format!("passbook:{}", p.uid), delta * n);
        }
    }
    let gd = m.gd.clone();
    let devices: Vec<_> = std::iter::once(&m.players[seat])
        .chain(
            m.players
                .iter()
                .enumerate()
                .filter(|(i, p)| *i != seat && p.alive)
                .map(|(_, p)| p),
        )
        .filter_map(|p| p.band_id.as_deref())
        .filter_map(|id| gd.band(id))
        .flat_map(|b| array(&b["buffs"]))
        .filter(|b| b["key"] == "auto_chess_change_map")
        .flat_map(crate::band_commands::params_of)
        .filter(|(k, _)| k.starts_with("trap_") && k.contains('#'))
        .collect();
    let ps = &mut m.players[seat];
    for (k, v) in devices {
        ps.device_overrides[k] = json!(truthy(&v));
        ps.invalidate_deploy_map();
    }
}

fn content_info(m: &Match, seat: usize, ev: &mut Value) {
    if !ev["input"].is_object() {
        return;
    }
    let ps = &m.players[seat];
    let teammates: Vec<_> = m
        .players
        .iter()
        .enumerate()
        .filter(|(i, p)| *i != seat && p.alive)
        .map(|(_, p)| p)
        .collect();
    let mut bands: Vec<_> = std::iter::once(ps)
        .chain(teammates.iter().copied())
        .filter_map(|p| p.band_id.as_deref())
        .collect();
    if m.team_medic_granted() && !bands.contains(&"band_amedic") {
        bands.push("band_amedic");
    }
    let hand: Vec<_> = ps.hand.iter().enumerate().filter_map(|(i,p)| {
        let p = p.as_ref().filter(|p| p.kind == PieceKind::Chess)?;
        let position = ps.chess(&m.gd,&p.id).and_then(|r| r["position"].as_str()).filter(|v| !v.is_empty()).map(str::to_uppercase);
        Some(json!({"slot":i,"id":p.id,"bonds":piece_bonds(&m.gd,ps,p,&m.state.rules),"position":position}))
    }).collect();
    let stats: serde_json::Map<_, _> =
        ["refreshes", "buys", "sells", "spent", "gainedChess", "arts"]
            .into_iter()
            .map(|k| {
                (
                    k.to_owned(),
                    json!(ps.round.get(k).map_or(0., number) as i32),
                )
            })
            .collect();
    ev["input"]["contentInfo"] = json!({"round":m.state.round,"kind":ev["kind"],"shopLevel":ps.shop.level,"funds":ps.funds,
        "handUnits":ps.hand.iter().flatten().count(),"handChess":hand.len(),"handPieces":hand,"roundStats":stats,
        "matchBands":bands,"teammates":teammates.iter().map(|p| json!({"playerId":p.player_id,"bandId":p.band_id})).collect::<Vec<_>>()});
}

fn persistent_event(m: &mut Match, seat: usize, hook: &str, reference: &Value, ev: &Value) -> bool {
    let params = &reference["params"];
    let id = &reference["id"];
    match (reference["key"].as_str().unwrap_or_default(), hook) {
        ("effect:builtin_round_coin", "onRoundStart") => {
            m.players[seat].add_funds(number(&params["count"]).max(0.));
        }
        ("effect:builtin_gift", "onRoundStart") => {
            let gd = m.gd.clone();
            let chess = params["chessId"]
                .as_str()
                .filter(|id| gd.chess(id).is_some());
            let to = chess.and_then(|id| {
                m.players
                    .iter()
                    .position(|p| p.alive && params["toPlayerId"] == p.player_id)
                    .or_else(|| {
                        let bonds: Vec<_> = array(if params["bonds"].is_array() {
                            &params["bonds"]
                        } else {
                            &gd.chess(id).unwrap()["bonds"]
                        })
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                        most_bond_mate(m, seat, &bonds, 0)
                    })
            });
            if to.zip(chess).is_none_or(|(to, chess)| {
                m.grant_chess(to, chess, "effect:builtin_gift", false, true)
                    .is_some()
            }) {
                m.players[seat].effects.retain(|r| r["id"] != *id);
            }
        }
        ("effect:builtin_next_buy_elite" | "effect:builtin_next_buy_golden_item", "onBuy") => {
            let elite = reference["key"] == "effect:builtin_next_buy_elite";
            let kind = if elite { "chess" } else { "item" };
            if ev["kind"] == kind
                && let Some(uid) = ev["piece"]["uid"].as_u64()
            {
                let changed = if elite {
                    m.promote(seat, uid)
                } else {
                    m.upgrade_item(seat, uid)
                };
                if changed {
                    let effects = &mut m.players[seat].effects;
                    if let Some(i) = effects.iter().position(|r| r["id"] == *id) {
                        let n = effects[i]["counter"]
                            .as_f64()
                            .filter(|&n| n != 0.)
                            .unwrap_or(1.)
                            - 1.;
                        if n > 0. {
                            effects[i]["counter"] = json!(n);
                        } else {
                            effects.remove(i);
                        }
                    }
                }
            }
        }
        (key, "onPrepEnd") if key.starts_with("choice:") => {
            return m.update_tactic_gate(seat, reference);
        }
        _ => return false,
    }
    true
}

pub(crate) fn garrison_runs(g: &Value, hook: &str) -> bool {
    g["eventType"].as_str().and_then(garrison_hook) == Some(hook)
}

pub(crate) fn run(
    m: &mut Match,
    seat: usize,
    hook: &str,
    source: EffectSource<'_>,
    ev: &mut Value,
) -> bool {
    match source {
        EffectSource::Item { piece, holder } => item_event(m, seat, hook, piece, holder, ev),
        EffectSource::Persistent(r) => persistent_event(m, seat, hook, r, ev),
        EffectSource::Garrison {
            record,
            piece,
            area,
            copied_from,
        } => garrison_event(m, seat, hook, record, piece, area, copied_from, ev),
        EffectSource::Band(id) => band_event(m, seat, hook, id, ev),
        EffectSource::Bond(id) => bond_event(m, seat, hook, id, ev),
        EffectSource::Global(_) | EffectSource::Choice(_) => false,
    }
}

fn strings(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_str()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn counter(m: &Match, seat: usize, id: &str) -> f64 {
    m.players[seat]
        .counters
        .get(id)
        .and_then(Value::as_f64)
        .unwrap_or(0.)
}

fn set_counter(m: &mut Match, seat: usize, id: &str, n: f64) {
    m.players[seat].counters.insert(id.into(), json!(n));
}

fn active_bonds(m: &Match, seat: usize) -> Vec<String> {
    m.gd.bond_ids
        .iter()
        .filter(|&id| m.players[seat].bonds.get(id).is_some_and(|b| b.active))
        .cloned()
        .collect()
}

fn piece_tile(m: &Match, seat: usize, uid: u64) -> Option<(i32, i32)> {
    m.players[seat]
        .board
        .iter()
        .find(|(_, p)| p.uid == uid)
        .and_then(|(k, _)| crate::board::parse_key(k))
}

fn offset_piece(m: &Match, seat: usize, p: &Piece, steps: i32) -> Option<Piece> {
    let (r, c) = piece_tile(m, seat, p.uid)?;
    let (dr, dc) = simcore_model::grid::rotate_offset((0, steps), p.dir());
    let k = crate::board::tile_key((r + dr, c + dc));
    m.players[seat]
        .board
        .iter()
        .find(|(key, q)| *key == k && q.kind == PieceKind::Chess)
        .map(|(_, q)| q.clone())
}

fn garrison_records<'a>(
    gd: &'a GameData,
    ps: &'a crate::player_state::PlayerState,
    piece: &Piece,
) -> impl Iterator<Item = &'a Value> {
    ps.chess(gd, &piece.id)
        .into_iter()
        .flat_map(|r| array(&r["garrisonIds"]))
        .filter_map(|id| gd.garrison(id.as_str()?))
}

fn garrison_event(
    m: &mut Match,
    seat: usize,
    hook: &str,
    g: &Value,
    piece: &Piece,
    area: &str,
    copied_from: Option<&Piece>,
    ev: &mut Value,
) -> bool {
    let gd = m.gd.clone();
    let key = g["effectKey"].as_str().unwrap_or_default();
    let source = format!("garrison:{key}");
    let bb = &g["bb"];
    let bs = &g["bbStr"];
    let n = |k: &str, d: f64| bb.get(k).map(number).filter(|v| v.is_finite()).unwrap_or(d);
    let level = m.players[seat].shop.level;
    let desc = g["desc"].as_str().unwrap_or_default();
    let require =
        !desc.contains("无需激活") && (desc.contains("已激活") || desc.contains("激活且"));
    let p = map_piece(&m.players[seat], piece.uid)
        .cloned()
        .unwrap_or_else(|| piece.clone());
    let on_board = piece_tile(m, seat, p.uid);
    let bonds = |m: &Match, p: &Piece| piece_bonds(&gd, &m.players[seat], p, &m.state.rules);
    let add = |m: &mut Match, bonds: &[&str], amount: f64, active| {
        for b in bonds {
            m.add_layers(seat, b, amount, active, &source);
        }
    };
    let listed: Vec<_> = strings(&bs["bond"]).collect();
    let row_count = || {
        on_board.map_or(0., |(r, _)| {
            m.players[seat]
                .board
                .iter()
                .filter(|(k, q)| {
                    q.kind == PieceKind::Chess
                        && crate::board::parse_key(k).is_some_and(|(rr, _)| r == rr)
                })
                .count() as f64
        })
    };
    let same_row = row_count();
    let bypass = copied_from.is_some_and(|from| {
        g["eventType"] == "SERVER_PREP_START"
            && gd
                .chess(&p.id)
                .is_some_and(|r| r["charId"] == "char_128_plosis")
            && gd.chess(&from.id).is_some_and(|r| {
                matches!(
                    r["charId"].as_str(),
                    Some("char_474_glady" | "char_2026_yu")
                )
            })
    });
    let row_ok =
        bypass || bs["conditionkey"] != "character_same_row" || same_row >= n("check_count", 0.);
    let cap = |val| {
        if bb.get("max").is_some() {
            f64::min(val, n("max", 0.))
        } else {
            val
        }
    };
    let count = n("count", 0.);
    let multi = n("multi", 1.);
    match key {
        "SERVER_GAIN_CHAR" => {
            if let Some(id) = bs["chess"].as_str() {
                for _ in 0..n("count", 1.).min(10.) as i32 {
                    m.grant_chess(seat, id, &source, false, true);
                }
            }
        }
        "SERVER_ADD_BOND_ACTIVATED_RANDOM" => {
            let active = active_bonds(m, seat);
            for _ in 0..n("rand_count", 1.).min(10.) as i32 {
                if let Some(b) = pick(&mut m.rng.meta, &active) {
                    m.add_layers(seat, b, count, true, &source);
                }
            }
        }
        "SERVER_ADD_BOND_FRONT_ALL_LAYER" => {
            if let Some((r, c)) = on_board {
                let (dr, dc) = simcore_model::grid::rotate_offset((0, 1), p.dir());
                let board: Vec<_> = m.players[seat]
                    .board_order()
                    .into_iter()
                    .filter_map(|(k, q)| {
                        let (rr, cc) = crate::board::parse_key(k)?;
                        (q.kind == PieceKind::Chess
                            && (rr - r) * dc == (cc - c) * dr
                            && (rr - r) * dr + (cc - c) * dc > 0)
                            .then(|| q.clone())
                    })
                    .collect();
                for q in &board {
                    for b in bonds(m, q) {
                        m.add_layers(seat, &b, count, true, &source);
                    }
                }
            }
        }
        "SERVER_ADD_BOND" => {
            if row_ok {
                let covered: Vec<_> = garrison_records(&gd, &m.players[seat], &p)
                    .filter(|r| {
                        r["effectType"] == "SERVER_ADD_MULTIPLE_BOND"
                            && r["eventType"] == g["eventType"]
                            && r["desc"] == g["desc"]
                    })
                    .flat_map(|g| strings(&g["bbStr"]["bond"]))
                    .collect();
                let listed: Vec<_> = listed
                    .into_iter()
                    .filter(|b| !covered.contains(b))
                    .collect();
                add(m, &listed, count, require);
            }
        }
        "SERVER_ADD_BOND_CHESS_ALL" => {
            for b in bonds(m, &p) {
                m.add_layers(seat, &b, count, require, &source);
            }
        }
        "SERVER_ADD_MULTIPLE_BOND" => {
            let amounts: Vec<_> = strings(&bs["count"])
                .map(|s| s.parse::<f64>().unwrap_or(0.))
                .collect();
            for (i, b) in listed.into_iter().enumerate() {
                m.add_layers(
                    seat,
                    b,
                    amounts
                        .get(i)
                        .or_else(|| amounts.last())
                        .copied()
                        .unwrap_or(0.),
                    require,
                    &source,
                );
            }
        }
        "SERVER_ADD_BOND_METHOD" => {
            let ps = &m.players[seat];
            let amount = match bs["add_method"].as_str() {
                Some("shoplv") => f64::from(level),
                Some("round_gain_char") => ps.round.get("gainedChess").map_or(0., number).trunc(),
                Some("hand_count") => ps
                    .hand
                    .iter()
                    .flatten()
                    .filter(|p| p.kind == PieceKind::Chess)
                    .count() as f64,
                Some("same_row") => same_row,
                Some("same_bond_diff_lv") => {
                    for &b in &listed {
                        let tiers: std::collections::BTreeSet<_> = m.players[seat]
                            .board
                            .iter()
                            .filter(|(_, p)| {
                                p.kind == PieceKind::Chess && bonds(m, p).iter().any(|id| id == b)
                            })
                            .map(|(_, p)| gd.tier_of(&p.id))
                            .collect();
                        m.add_layers(seat, b, cap(tiers.len() as f64 * multi), require, &source);
                    }
                    return true;
                }
                _ => 0.,
            };
            add(m, &listed, cap(amount * multi), require);
        }
        "SERVER_ADD_BOND_ACTIVATED_MOST_LAYER" | "SERVER_ADD_ACT_BOND_DIFF_LV_MOST_LAYER" => {
            let ps = &m.players[seat];
            // noStack bonds are not candidates for 「层数最高的已激活盟约」.
            let best = active_bonds(m, seat)
                .into_iter()
                .filter(|id| !gd.no_stack(id))
                .rev()
                .max_by(|a, b| {
                    ps.layers
                        .get(a)
                        .copied()
                        .unwrap_or(0.)
                        .total_cmp(&ps.layers.get(b).copied().unwrap_or(0.))
                });
            if let Some(b) = best {
                let amount = if key == "SERVER_ADD_BOND_ACTIVATED_MOST_LAYER" {
                    count
                } else {
                    let tiers: std::collections::BTreeSet<_> = ps
                        .board
                        .iter()
                        .filter(|(_, p)| p.kind == PieceKind::Chess && bonds(m, p).contains(&b))
                        .map(|(_, p)| gd.tier_of(&p.id))
                        .collect();
                    tiers.len() as f64 * multi
                };
                m.add_layers(seat, &b, amount, true, &source);
            }
        }
        "SERVER_ADD_BOND_IN_HAND" => {
            let pieces: Vec<_> = m.players[seat]
                .hand
                .iter()
                .flatten()
                .filter(|p| p.kind == PieceKind::Chess)
                .cloned()
                .collect();
            for p in &pieces {
                for b in bonds(m, p) {
                    m.add_layers(seat, &b, count, true, &source);
                }
            }
        }
        "SERVER_ADD_BOND_POSITION" | "SERVER_ADD_BOND_POSITION_COUNT_SELL_PRICE" => {
            if on_board.is_some() {
                let other = offset_piece(m, seat, &p, if bs["dir"] == "behind" { -1 } else { 1 });
                for p in std::iter::once(&p).chain(other.as_ref()) {
                    let amount = if key == "SERVER_ADD_BOND_POSITION" {
                        count
                    } else {
                        m.players[seat].sell_price_of(&gd, p) * multi
                    };
                    for b in bonds(m, p) {
                        m.add_layers(seat, &b, amount, true, &source);
                    }
                }
            }
        }
        "SERVER_ADD_BOND_ROUND_COIN_COST" => {
            let spent = m.players[seat].round.get("spent").map_or(0., number);
            add(
                m,
                &listed,
                cap((spent / n("count", 1.).max(1.)).floor() * n("layer", 0.)),
                require,
            );
        }
        "SERVER_ADD_REFRESH_CNT_MULTIPLIER_BOND_LAYER" => {
            let r = m.players[seat].round.get("refreshes").map_or(0., number);
            let max = n("max_layer", 0.);
            let amount = r * n("multiplier", 0.);
            add(
                m,
                &listed,
                if max > 0. { amount.min(max) } else { amount },
                require,
            );
        }
        "SERVER_GAIN_BOND_LAYER_BY_REFRESH_CNT" if hook == "onRefresh" => {
            if !truthy(&ev["trigger"]) && p.uid != 0 {
                let ps = &mut m.players[seat];
                let round = m.state.round;
                let counter = "garrison:SERVER_GAIN_BOND_LAYER_BY_REFRESH_CNT:refreshes";
                let next = if let Some(loc) = ps.find(p.uid) {
                    crate::player_state::PlayerState::bump_piece_round_count(
                        ps.piece_at_mut(loc).unwrap(),
                        round,
                        counter,
                        1.,
                    )
                } else {
                    crate::player_state::PlayerState::piece_round_count(&p, round, counter) + 1.
                };
                if next == n("refresh_cnt", 1.) {
                    add(m, &listed, n("layer", 0.), require);
                }
            }
        }
        "SERVER_CHESS_PRICE" if hook == "onPrice" => {
            if let Some(price) = bb["price"].as_f64() {
                price_delta(ev, -price);
            }
        }
        "SERVER_GAIN_EQUIP" => {
            if let Some(id) = bs["chess"].as_str() {
                for _ in 0..n("count", 1.).min(10.) as i32 {
                    m.acquire_item(
                        seat,
                        id,
                        ItemGain {
                            source: &source,
                            require_pool: false,
                            ..Default::default()
                        },
                    );
                }
            }
        }
        "SERVER_GAIN_FREE_REFRESH_COUNT" => {
            m.players[seat].shop.free_refreshes += n("count", 1.).max(0.) as i32
        }
        "SERVER_GAIN_RANDOM_EQUIP"
        | "SERVER_GAIN_RANDOM_EQUIP_CHESS_IN_POOL"
        | "SERVER_POOL_EQUIP" => {
            let rounds: Vec<_> = strings(&bs["round_list"])
                .filter_map(|s| s.parse::<i32>().ok())
                .collect();
            if key == "SERVER_GAIN_RANDOM_EQUIP_CHESS_IN_POOL"
                && !rounds.is_empty()
                && !rounds.contains(&m.state.round)
            {
                return true;
            }
            // One item per row when the blackboard has no count. The elite 酒神 garrison_158_b and 159_b rows both
            // carry the shared text 「获得两件随机装备」 (two rows, one item each), the normal 158_a 「一件」.
            for _ in 0..n("count", 1.).clamp(0., 10.) as i32 {
                let id = if key == "SERVER_POOL_EQUIP" {
                    roll_garrison_equip(
                        m,
                        seat,
                        bs["pool"].as_str(),
                        g["garrisonId"].as_str().is_some_and(|s| s.ends_with("_b")),
                    )
                } else {
                    let from_pool = bs["pool"]
                        .as_str()
                        .and_then(|id| m.roll_meta_pool(seat, id))
                        .filter(|(kind, _)| *kind == PieceKind::Item)
                        .map(|(_, id)| id);
                    from_pool.or_else(|| m.roll_item_id(None, None, level, 6, &[]))
                };
                if let Some(id) = id {
                    grant_item(m, seat, &id, &source);
                }
            }
        }
        "SERVER_POOL_CHAR" => {
            if row_ok && let Some(pool) = bs["pool"].as_str() {
                for _ in 0..n("count", 1.).min(10.) as i32 {
                    if let Some((PieceKind::Chess, id)) = m.roll_meta_pool(seat, pool) {
                        m.grant_chess(seat, &id, &source, false, true);
                    }
                }
            }
        }
        "SERVER_MOST_BOND" => {
            if row_ok {
                let mut best = vec![];
                let mut count = 0;
                for id in &gd.bond_ids {
                    if g["eventType"] == "SERVER_CHESS_SOLD"
                        && gd
                            .bond(id)
                            .is_some_and(|r| r["countMode"] == "BOARD_ALL_CHESS")
                    {
                        continue;
                    }
                    let n = m.players[seat].bonds.get(id).map_or(0, |b| b.count);
                    if n > count {
                        best.clear();
                        count = n;
                    }
                    if n == count && n > 0 {
                        best.push(id);
                    }
                }
                crate::shuffle(&mut m.rng.meta, &mut best);
                let own = (desc.contains("自身除外") || desc.contains("无法获得自身"))
                    .then(|| gd.base_id_of(&p.id));
                for b in best {
                    let filter =
                        |id: &str| own.as_ref().is_none_or(|own| *own != gd.base_id_of(id));
                    if let Some(id) =
                        m.roll_meta_chess(seat, level.clamp(1, 6), None, Some(b), Some(&filter))
                        && m.grant_chess(seat, &id, &source, false, true).is_some()
                    {
                        break;
                    }
                }
            }
        }
        "SERVER_ONCE_GOLD" | "SERVER_ONCE_GOLD_WITH_BOND_CONDITION" => {
            let ps = &mut m.players[seat];
            if key == "SERVER_ONCE_GOLD"
                || area != "hand"
                || listed
                    .iter()
                    .any(|b| ps.bonds.get(*b).is_some_and(|b| b.active))
            {
                ps.pending_funds += count.trunc().max(0.);
            }
        }
        "SERVER_SELL_CHESS_GAIN_SPECIAL_GOODS" if hook == "onSold" => {
            let pool = bs[format!("pool{level}")]
                .as_str()
                .or(bs["max_pool"].as_str())
                .unwrap_or_default();
            let tier = int(&gd.choices()["pools"][pool]["tier"]);
            let count = int(&gd.reward_offer()["count"]).unwrap_or(3).max(1) as usize;
            let mut ids = vec![];
            for _ in 0..count * 4 {
                if ids.len() >= count {
                    break;
                }
                if let Some((PieceKind::Chess, id)) = m.roll_meta_pool(seat, pool)
                    && !ids.contains(&id)
                {
                    ids.push(id);
                }
            }
            if !ids.is_empty() || tier.is_some() {
                let label = gd.chess(&p.id).and_then(|c| c["name"].as_str());
                m.push_reward_offer(
                    seat,
                    &source,
                    tier,
                    (!ids.is_empty()).then_some(&ids),
                    label,
                    None,
                );
            }
        }
        "SERVER_TRIGGER_ANOTHER"
        | "SERVER_TRIGGER_FRONT_COUNT"
        | "SERVER_FRONT_SAME_EFFECT_PREP_FIN"
        | "SERVER_FRONT_SAME_EFFECT_PREP_START" => {
            let event = bs["event"].as_str().unwrap_or("SERVER_GAIN");
            if key == "SERVER_TRIGGER_FRONT_COUNT" {
                for i in 1..=n("count", 1.).min(8.) as i32 {
                    if let Some(front) = offset_piece(m, seat, &p, i) {
                        m.trigger_garrisons(seat, front.uid, event);
                    }
                }
            } else if key == "SERVER_TRIGGER_ANOTHER" {
                let target = if bs["scope"] == "front" {
                    offset_piece(m, seat, &p, 1)
                } else {
                    let ps = &m.players[seat];
                    ps.board
                        .iter()
                        .filter(|(_, q)| {
                            q.uid != p.uid
                                && q.kind == PieceKind::Chess
                                && garrison_records(&gd, ps, q).any(|r| r["eventType"] == event)
                        })
                        .max_by_key(|(k, _)| crate::board::parse_key(k))
                        .map(|(_, q)| q.clone())
                };
                if let Some(q) = target {
                    m.trigger_garrisons(seat, q.uid, event);
                }
            } else {
                let event = if key.ends_with("FIN") {
                    "SERVER_PREP_FIN"
                } else {
                    "SERVER_PREP_START"
                };
                let mut target = offset_piece(m, seat, &p, 1);
                for _ in 0..8 {
                    let Some(q) = target.as_ref() else {
                        break;
                    };
                    let gs: Vec<_> = garrison_records(&gd, &m.players[seat], q)
                        .filter(|g| g["eventType"] == event)
                        .collect();
                    if gs.is_empty() {
                        target = None;
                        break;
                    }
                    if !gs.iter().all(|g| g["effectKey"] == key) {
                        break;
                    }
                    target = offset_piece(m, seat, q, 1);
                }
                if let Some(q) = target.filter(|q| q.uid != p.uid) {
                    m.trigger_garrisons_as(seat, q.uid, event, Some(p.uid));
                }
            }
        }
        "SERVER_SELF_SELL_PRICE_DELTA" | "SERVER_SELF_SELL_PRICE_FIXED" => {
            let fixed = key == "SERVER_SELF_SELL_PRICE_FIXED";
            if (fixed || on_board.is_some())
                && let Some(loc) = m.players[seat].find(p.uid)
            {
                let p = m.players[seat].piece_at_mut(loc).unwrap();
                let (price, bonus) = if fixed {
                    (n("price", 0.), 0.)
                } else {
                    let price = p
                        .meta
                        .get("sellPrice")
                        .and_then(Value::as_f64)
                        .unwrap_or_else(|| gd.sell_price(&p.id));
                    let bonus = p
                        .meta
                        .get("sellBonus")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.);
                    let mut add = count;
                    if bb.get("max").is_some() {
                        add = add.min((n("max", 0.) - bonus).max(0.));
                    }
                    let limit = desc
                        .split_once("至多为")
                        .and_then(|(_, s)| s.split(|c: char| !c.is_ascii_digit()).next())
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(f64::INFINITY);
                    let next = (price + add.max(0.)).min(limit).max(price);
                    (next, bonus + next - price)
                };
                p.meta.insert("sellPrice".into(), json!(price));
                p.meta.insert("sellBonus".into(), json!(bonus));
                if fixed {
                    p.meta.insert("sellFixed".into(), json!(true));
                }
            }
        }
        "SERVER_GAIN_SPECIAL_REFRESH_BOND_CHAR" => {
            if let Some(b) = bs["bond"].as_str().filter(|b| gd.bond(b).is_some()) {
                if n("count", 1.) > 0. {
                    let jobs = m.players[seat]
                        .shop
                        .extra
                        .entry("bondRefresh")
                        .or_insert_with(|| json!([]));
                    if let Some(a) = jobs.as_array_mut() {
                        a.push(json!({"bond":b,"count":n("count",1.).trunc()}));
                    }
                }
            }
        }
        "SERVER_UPGRADE_SELF_EQUIP" => {
            if on_board.is_some() {
                for it in p.items.iter().flatten() {
                    let Some(rec) = gd.item(&it.id).filter(|r| !truthy(&r["isGolden"])) else {
                        continue;
                    };
                    let Some(id) = rec["upgradeChessId"]
                        .as_str()
                        .or(rec["goldenId"].as_str())
                        .filter(|id| gd.item(id).is_some())
                    else {
                        continue;
                    };
                    let ps = &mut m.players[seat];
                    if let Some(loc) = ps.find(it.uid)
                        && let Some(mut item) = ps.detach(loc)
                    {
                        item.id = id.into();
                        let _ = ps.stow(&gd, item, m.state.is_prep(), Default::default());
                        m.recompute_player(seat);
                    }
                }
            }
        }
        "SERVER_ADD_BOND_UPGRADE_LAYER" | "SERVER_GAIN_FREE_REFRESH_UPGRADE_COUNT" => {
            let counter_key = format!(
                "garrison:upgrade:{}:{key}",
                gd.base_id_of(&copied_from.unwrap_or(&p).id)
            );
            let fired = counter(m, seat, &counter_key).floor().max(0.);
            let cap = if bb.get("max_count").is_some() {
                count + n("max_count", 0.)
            } else {
                f64::INFINITY
            };
            let amount = (count
                + (fired / n("n", 1.).floor().max(1.)).floor() * n("delta_count", 0.))
            .min(cap)
            .max(0.);
            set_counter(m, seat, &counter_key, fired + 1.);
            if key == "SERVER_ADD_BOND_UPGRADE_LAYER" {
                add(m, &listed, amount, require);
            } else {
                m.players[seat].shop.free_refreshes += amount as i32;
            }
        }
        "SERVER_ADD_ACTIVATED_BOND_BY_ALIVE_CHAR" if hook == "onBattleResult" => {
            let mut living = array(&ev["result"]["unitsEnd"])
                .iter()
                .filter(|u| {
                    u["alive"] == true
                        && u["defId"].as_str().is_some_and(|id| gd.chess(id).is_some())
                })
                .count() as f64;
            if bb.get("max_count").is_some() {
                living = living.min(n("max_count", 0.));
            }
            if listed == ["SELF"] {
                for b in bonds(m, &p) {
                    m.add_layers(seat, &b, living * count, true, &source);
                }
            } else {
                add(m, &listed, living * count, true);
            }
        }
        "SERVER_CONVERT_TEMP_BOND" | "SERVER_CONVERT_TEMP_BOND_BY_BOND_CHAR"
            if hook == "onBattleResult" =>
        {
            if let Some(b) = bs["bond"].as_str() {
                let want = if key == "SERVER_CONVERT_TEMP_BOND" {
                    count
                } else {
                    let filter = bs["bond2"].as_str().unwrap_or(b);
                    m.players[seat]
                        .board
                        .iter()
                        .filter(|(_, p)| {
                            p.kind == PieceKind::Chess && bonds(m, p).iter().any(|b| b == filter)
                        })
                        .count() as f64
                        * count
                };
                if let Some(gains) = m.players[seat]
                    .deferred
                    .get_mut("tempLayers")
                    .and_then(Value::as_object_mut)
                    && let Some(have) = gains.get(b).and_then(Value::as_f64).filter(|n| *n > 0.)
                {
                    let take = want.trunc().max(0.).min(have.floor());
                    if take >= have {
                        gains.shift_remove(b);
                    } else {
                        gains.insert(b.into(), json!(have - take));
                    }
                    m.add_layers(seat, b, take, false, &source);
                }
            }
        }
        "SERVER_ADD_BOND_BOARD_SELL_PRICE" => {
            let ps = &m.players[seat];
            let sum = ps
                .board
                .iter()
                .filter(|(_, p)| p.kind == PieceKind::Chess)
                .map(|(_, p)| ps.sell_price_of(&gd, p))
                .sum::<f64>();
            add(m, &listed, cap(sum * multi), require);
        }
        "SERVER_ADD_BOND_BOARD_EQUIP_CHAR" => {
            let pieces = m.players[seat]
                .board
                .iter()
                .filter(|(_, p)| {
                    p.kind == PieceKind::Chess && p.items.as_ref().is_some_and(|v| !v.is_empty())
                })
                .count();
            for _ in 0..pieces {
                add(m, &listed, count, require);
            }
        }
        _ => return false,
    }
    true
}

fn roll_garrison_equip(
    m: &mut Match,
    seat: usize,
    pool: Option<&str>,
    golden: bool,
) -> Option<String> {
    let id = pool?;
    let gd = m.gd.clone();
    let row = &gd.choices()["pools"][id];
    let weights = array(&row["goldenWeights"]);
    let list = array(&row["weighted"]);
    if golden && !weights.is_empty() && weights.len() == list.len() {
        let pairs: Vec<_> = list
            .iter()
            .zip(weights)
            .filter_map(|(r, w)| {
                let id = r[0].as_str().filter(|id| gd.item(id).is_some())?;
                let w = number(w);
                (w > 0.).then_some((id, w))
            })
            .collect();
        if let Some(id) = crate::waves::weighted_pick(&mut m.rng.meta, &pairs) {
            return Some((*id).into());
        }
    }
    m.roll_meta_pool(seat, id)
        .filter(|(kind, _)| *kind == PieceKind::Item)
        .map(|(_, id)| id)
}

fn chess_slots(m: &Match, seat: usize) -> Vec<usize> {
    m.players[seat]
        .shop
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s["kind"] == "chess" && !truthy(&s["sold"]))
        .map(|(i, _)| i)
        .collect()
}

fn has_bond(m: &Match, seat: usize, id: &Value, bond: &Value) -> bool {
    id.as_str()
        .and_then(|id| m.players[seat].chess(&m.gd, id))
        .is_some_and(|r| array(&r["bonds"]).contains(bond))
}

fn round_counter(m: &mut Match, seat: usize, key: &str) -> f64 {
    let r = f64::from(m.state.round);
    let stamp = format!("{key}:r");
    if counter(m, seat, &stamp) != r {
        set_counter(m, seat, &stamp, r);
        set_counter(m, seat, key, 0.);
    }
    counter(m, seat, key)
}

pub(crate) fn band_offer_label(record: &Value) -> Option<&str> {
    record["effectName"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| record["name"].as_str())
        .filter(|s| !s.is_empty())
}

fn grant_band(m: &mut Match, seat: usize, id: &str, require: bool) -> bool {
    if m.gd.item(id).is_some() {
        m.acquire_item(
            seat,
            id,
            ItemGain {
                source: "band",
                require_pool: require,
                ..Default::default()
            },
        )
        .is_some()
    } else {
        m.grant_chess(seat, id, "band", false, require).is_some()
    }
}

fn roll_band_items(
    m: &mut Match,
    seat: usize,
    pool: &str,
    n: i32,
    exclude: &[String],
) -> Vec<String> {
    if m.gd.choices()["pools"][pool]["kind"] != "equip" {
        return vec![];
    }
    let level = m.players[seat].shop.level;
    let mut out = vec![];
    for _ in 0..if exclude.is_empty() { n * 6 } else { n } {
        if out.len() >= n as usize {
            break;
        }
        let mut ex = exclude.to_vec();
        if !ex.is_empty() {
            ex.extend(out.iter().cloned());
        }
        let Some(id) = m.roll_item_id(Some(pool), None, 6, level, &ex) else {
            break;
        };
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn band_event(m: &mut Match, seat: usize, hook: &str, id: &str, ev: &mut Value) -> bool {
    let gd = m.gd.clone();
    let band = gd.band(id).unwrap_or(&Value::Null);
    let skill = crate::band_commands::command_skill(&gd, &m.players[seat]).unwrap_or(band);
    let mut keys = Vec::new();
    for b in array(&skill["buffs"]) {
        let key = b["key"].as_str().unwrap_or_default();
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    let mut matched = false;
    for key in keys {
        let params: Vec<_> = array(&skill["buffs"])
            .iter()
            .filter(|b| b["key"] == key)
            .map(|b| Value::Object(crate::band_commands::params_of(b)))
            .collect();
        let p = &params[0];
        let n = |k: &str, d| {
            p.get(k)
                .map(number)
                .filter(|n| n.is_finite())
                .map_or(d, |n| n.trunc() as i32)
        };
        let times = |k, d| n(k, d).clamp(1, 32); // shared/plugins official shipped count limits are data-bounded.
        let round = m.state.round;
        let level = m.players[seat].shop.level.max(1);
        let bond = p["bond"].as_str();
        let regulation = gd.config()["version"]["family"] == "regulation";
        match (key, hook) {
            ("prep_finish_char_bond_add_layer", "onPrepEnd") => {
                let amount = n("layer", 0);
                if amount <= 0 {
                    continue;
                }
                let mut tiers = std::collections::BTreeMap::<i32, Vec<Piece>>::new();
                for (_, p) in m.players[seat]
                    .board_order()
                    .into_iter()
                    .filter(|(_, p)| p.kind == PieceKind::Chess)
                {
                    tiers.entry(gd.tier_of(&p.id)).or_default().push(p.clone());
                }
                for choices in tiers.values() {
                    if let Some(p) = pick(&mut m.rng.meta, choices) {
                        for bond in piece_bonds(&gd, &m.players[seat], p, &m.state.rules) {
                            m.add_layers(seat, &bond, f64::from(amount), regulation, "band");
                        }
                    }
                }
            }
            ("band_first_self_refresh_present_char", "onRefresh") => {
                if m.players[seat].round.get("refreshes").map_or(0., number) > 2. {
                    continue;
                }
                let idx = chess_slots(m, seat);
                let mut others: Vec<_> = idx
                    .iter()
                    .copied()
                    .filter(|&i| {
                        !has_bond(m, seat, &m.players[seat].shop.slots[i]["id"], &p["bond"])
                    })
                    .collect();
                let mut have = idx.len() - others.len();
                crate::shuffle(&mut m.rng.meta, &mut others);
                for i in others {
                    if have >= times("count", 1) as usize {
                        break;
                    }
                    let Some(id) = m.roll_meta_chess(seat, level, None, bond, None) else {
                        break;
                    };
                    m.set_shop_slot(seat, i, "chess", Some(&id), None, None);
                    have += 1;
                }
            }
            ("band_shop_refresh_copy_max_lv_char", "onRefresh") => {
                let slots = &m.players[seat].shop.slots;
                let idx = chess_slots(m, seat);
                if idx.len() < 2 {
                    continue;
                }
                let tier = |i: usize| gd.tier_of(slots[i]["id"].as_str().unwrap_or_default());
                let best = idx.iter().copied().map(tier).max().unwrap();
                let src: Vec<_> = idx.iter().copied().filter(|&i| tier(i) == best).collect();
                let i = *pick(&mut m.rng.meta, &src).unwrap();
                let dst: Vec<_> = idx.into_iter().filter(|&j| j != i).collect();
                let j = *pick(&mut m.rng.meta, &dst).unwrap();
                let id = slots[i]["id"].as_str().unwrap().to_owned();
                m.set_shop_slot(seat, j, "chess", Some(&id), None, Some(true));
            }
            (
                "preparation_start_gain_chess_from_round"
                | "preparation_start_gain_chess_every_n_round",
                "onPrepStart",
            ) => {
                let recurring = key == "preparation_start_gain_chess_every_n_round";
                for p in &params {
                    let r = number(&p["round"]).trunc() as i32;
                    if (if recurring {
                        r > 0 && round % r == 0
                    } else {
                        p.get("round").is_some() && round == r
                    }) && let Some(id) = p["chess"].as_str().or(p["chess_id"].as_str())
                    {
                        for _ in 0..int(&p["count"]).unwrap_or(1).clamp(1, 32) {
                            grant_band(m, seat, id, recurring);
                        }
                    }
                }
            }
            ("give_coin_in_round", "onIncome") => {
                for p in &params {
                    if int(&p["round"]) == Some(round) {
                        ev["income"] = json!(number(&p["coin"]).trunc().max(0.));
                    }
                }
            }
            ("prep_start_gain_chess_from_pool_in_round", "onPrepStart") => {
                for p in &params {
                    if int(&p["round"]) == Some(round)
                        && let Some(pool) = p["pool"].as_str()
                    {
                        for _ in 0..int(&p["count"]).unwrap_or(1).clamp(1, 32) {
                            if let Some((_, id)) = m.roll_meta_pool(seat, pool) {
                                grant_band(m, seat, &id, true);
                            }
                        }
                    }
                }
            }
            ("band_coin_cost_gain_random_char_by_shop_level", "onSpend") => {
                let step = f64::from(n("coin_cnt", 0));
                let amount = number(&ev["amount"]);
                if step <= 0. || amount <= 0. {
                    continue;
                }
                let k = "band:kirara:acc";
                bump(&mut m.players[seat].counters, k, amount);
                for _ in 0..10000 {
                    let acc = counter(m, seat, k);
                    if acc < step {
                        break;
                    }
                    set_counter(m, seat, k, acc - step);
                    for _ in 0..times("count", 1) {
                        if let Some(id) = m.roll_meta_chess(seat, level, None, None, None) {
                            grant_band(m, seat, &id, true);
                        }
                    }
                }
            }
            (
                "up_shop_next_refresh_must_present_bond_char" | "shop_up_bond_refresh_once",
                "onLevelUp",
            ) => {
                if strings(&p["lvlist"])
                    .filter_map(|s| s.parse::<i32>().ok())
                    .any(|lv| ev["level"] == lv)
                {
                    bump(&mut m.players[seat].counters, "band:pepe:special", 1.);
                }
            }
            (
                "up_shop_next_refresh_must_present_bond_char" | "shop_up_bond_refresh_once",
                "onRefresh",
            ) => {
                if counter(m, seat, "band:pepe:special") <= 0. {
                    continue;
                }
                bump(&mut m.players[seat].counters, "band:pepe:special", -1.);
                for i in chess_slots(m, seat) {
                    if has_bond(m, seat, &m.players[seat].shop.slots[i]["id"], &p["bond"]) {
                        continue;
                    }
                    let Some(id) = m.roll_meta_chess(seat, level, None, bond, None) else {
                        break;
                    };
                    m.set_shop_slot(seat, i, "chess", Some(&id), None, None);
                }
            }
            ("gain_bond_char_per_round", "onRoundStart") => {
                let r0 = n("round", 1);
                if round >= r0 && (round - r0) % n("preround", 1).max(1) == 0 {
                    for _ in 0..times("count", 1) {
                        let id = m
                            .roll_meta_chess(seat, level, None, bond, None)
                            .or_else(|| {
                                (!regulation)
                                    .then(|| m.roll_meta_chess(seat, 6, None, bond, None))
                                    .flatten()
                            });
                        if let Some(id) = id {
                            grant_band(m, seat, &id, true);
                        }
                    }
                }
            }
            ("first_buy_in_round_char_price_change" | "round_buy_bond_char_price", "onPrice") => {
                if ev["kind"] == "chess"
                    && has_bond(m, seat, &ev["id"], &p["bond"])
                    && counter(m, seat, "band:sciurus:r") != f64::from(round)
                {
                    ev["price"] = json!(number(&ev["price"]).min(f64::from(n("price", 1))).max(0.));
                }
            }
            ("first_buy_in_round_char_price_change" | "round_buy_bond_char_price", "onBuy") => {
                if ev["kind"] == "chess" && has_bond(m, seat, &ev["slot"]["id"], &p["bond"]) {
                    set_counter(m, seat, "band:sciurus:r", f64::from(round));
                }
            }
            ("band_cost_coin_reach_cnt_gain_chess_from_pool", "onSpend") => {
                if counter(m, seat, "band:paganini:done") > 0. {
                    continue;
                }
                bump(
                    &mut m.players[seat].counters,
                    "band:paganini:spent",
                    number(&ev["amount"]).trunc().max(0.),
                );
                if counter(m, seat, "band:paganini:spent") >= f64::from(n("coin_cnt", 0))
                    && let Some((_, id)) =
                        p["pool"].as_str().and_then(|p| m.roll_meta_pool(seat, p))
                    && grant_band(m, seat, &id, true)
                {
                    set_counter(m, seat, "band:paganini:done", 1.);
                }
            }
            ("round_start_bond_check_gain_layer", "onRoundStart") => {
                if round == n("round", -1) {
                    let active = active_bonds(m, seat);
                    let value = if active.len() as i32 == n("factioncount", 1) {
                        n("count1", 0)
                    } else {
                        n("count2", 0)
                    };
                    for id in active
                        .into_iter()
                        .filter(|id| gd.bond(id).is_some_and(|r| !truthy(&r["noStack"])))
                    {
                        m.add_layers(seat, &id, f64::from(value), true, "band");
                    }
                }
            }
            ("up_shop_add_special_goods", "onLevelUp") => {
                let Some(pool) = p["pool"].as_str() else {
                    continue;
                };
                let cathy = band["effectRef"].as_str().unwrap_or(id) == "band_cathy";
                let exclude: Vec<_> = if cathy && counter(m, seat, "band:cathy:cellTaken") > 0. {
                    crate::entries(&gd.raw()["items"])
                        .filter(|(id, r)| !truthy(&r["isGolden"]) && is_mutation_cell(&gd, id))
                        .map(|(k, _)| k.clone())
                        .collect()
                } else {
                    vec![]
                };
                let ids = roll_band_items(m, seat, pool, times("count", 3), &exclude);
                m.push_item_offer(
                    seat,
                    &ids,
                    if cathy { "band:band_cathy" } else { "band" },
                    None,
                    band_offer_label(band),
                    None,
                );
            }
            ("coin_carry_over", "onIncome") => {
                let cap = n("capital", 0);
                let funds = m.players[seat].funds;
                if cap > 0 && funds >= f64::from(cap) {
                    let bonus = ((funds / f64::from(cap)).floor() * f64::from(n("interest", 0)))
                        .min(f64::from(n("max", i32::MAX)));
                    if bonus > 0. {
                        ev["income"] = json!(number(&ev["income"]).trunc() + bonus);
                    }
                }
            }
            ("round_start_activate_char_chess_effect_in_board", "onRoundStart") => {
                let event = p["event_type"].as_str().unwrap_or("SERVER_GAIN");
                let ps = &m.players[seat];
                let mut candidates: Vec<_> = ps
                    .board
                    .iter()
                    .filter(|(_, p)| {
                        p.kind == PieceKind::Chess
                            && garrison_records(&gd, ps, p).any(|g| g["eventType"] == event)
                    })
                    .filter_map(|(k, p)| crate::board::parse_key(k).map(|(r, c)| ((-c, r), p.uid)))
                    .collect();
                candidates.sort_by_key(|(tile, _)| *tile);
                for (_, uid) in candidates.into_iter().take(times("count", 1) as usize) {
                    m.trigger_garrisons(seat, uid, event);
                }
            }
            ("first_sell_char_chess_exchange_char_chess_in_shop", "onSold") => {
                let Some(id) = ev["piece"]["id"]
                    .as_str()
                    .filter(|id| gd.chess(id).is_some_and(|r| !truthy(&r["isGolden"])))
                else {
                    continue;
                };
                let used = round_counter(m, seat, "band:vodfox");
                if used >= f64::from(n("count", 1).max(1)) {
                    continue;
                }
                let idx = chess_slots(m, seat);
                let Some(&i) = pick(&mut m.rng.meta, &idx) else {
                    continue;
                };
                let incoming = m.players[seat].shop.slots[i]["id"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                if grant_band(m, seat, &incoming, true) {
                    m.set_shop_slot(seat, i, "chess", Some(id), None, None);
                    ev["gain"] = json!(0);
                    bump(&mut m.players[seat].counters, "band:vodfox", 1.);
                }
            }
            ("round_start_gain_char_chess_in_shop_every_n_round", "onPrepStart") => {
                let every = n("round", 0);
                if every <= 0 || round % every != 0 {
                    continue;
                }
                for _ in 0..times("count", 1) {
                    let idx = chess_slots(m, seat);
                    let Some(&i) = pick(&mut m.rng.meta, &idx) else {
                        break;
                    };
                    let id = m.players[seat].shop.slots[i]["id"]
                        .as_str()
                        .unwrap()
                        .to_owned();
                    if grant_band(m, seat, &id, true) {
                        m.set_shop_slot(seat, i, "chess", None, None, None);
                    }
                }
            }
            (
                "round_start_gain_coin_by_bond_char_chess_buy" | "buy_bond_char_gain_coin",
                "onBuy",
            ) => {
                if ev["kind"] == "chess" && has_bond(m, seat, &ev["slot"]["id"], &p["bond"]) {
                    let used = round_counter(m, seat, "band:mlynar");
                    let add =
                        f64::from(n("count", 1)).min(f64::from(n("max_count", i32::MAX)) - used);
                    if add > 0. {
                        m.players[seat].pending_funds += add;
                        bump(&mut m.players[seat].counters, "band:mlynar", add);
                    }
                }
            }
            ("refresh_shop_count_gain_coin_bond_char_chess", "onRefresh") => {
                let every = n("refresh_count", 0);
                if every <= 0 {
                    continue;
                }
                let total = if regulation {
                    m.players[seat].round.get("refreshes").map_or(0., number)
                } else {
                    bump(&mut m.players[seat].counters, "band:chiave:refreshes", 1.);
                    counter(m, seat, "band:chiave:refreshes")
                };
                if total % f64::from(every) != 0.
                    || round_counter(m, seat, "band:chiave") >= f64::from(n("max_count", i32::MAX))
                {
                    continue;
                }
                if let Some(id) = m.roll_meta_chess(seat, level, None, bond, None)
                    && grant_band(m, seat, &id, true)
                {
                    bump(&mut m.players[seat].counters, "band:chiave", 1.);
                }
            }
            ("preparation_start_add_special_goods_every_n_round", "onPrepStart") => {
                let every = n("round", 0);
                if every <= 0 || round % every != 0 {
                    continue;
                }
                if let Some(pool) = p["pool"].as_str() {
                    let ids = roll_band_items(m, seat, pool, times("refresh_cnt", 2), &[]);
                    for _ in 0..times("choice_cnt", 1) {
                        m.push_item_offer(seat, &ids, "band", None, band_offer_label(band), None);
                    }
                }
            }
            _ => continue,
        }
        matched = true;
    }
    matched
}

fn buff_params(rec: &Value, key: &str) -> Value {
    array(&rec["buffs"])
        .iter()
        .find(|b| b["key"] == key)
        .map(|b| Value::Object(crate::band_commands::params_of(b)))
        .unwrap_or(Value::Null)
}

fn visi_discount(record: &Value) -> Value {
    let tier2 = buff_params(record, "bond_goods_disc_tier2");
    if !tier2["layer_list"].is_null() {
        return tier2;
    }
    let modern = buff_params(record, "bond_multi_layer_char_goods_price_bond_discount");
    if !modern["layer1"].is_null() {
        return modern;
    }
    let own = buff_params(record, "bond_layer_char_goods_price_bond_discount");
    let all = buff_params(record, "bond_layer_char_goods_price_discount");
    json!({"layer1":own["layer"],"layer2":all["layer"],"discount":all.get("discount").unwrap_or(&own["discount"]),"bond":own["bond"]})
}

fn bond_event(m: &mut Match, seat: usize, hook: &str, id: &str, ev: &mut Value) -> bool {
    let gd = m.gd.clone();
    let record = gd.bond(id).unwrap_or(&Value::Null);
    let active = m.players[seat].bonds.get(id).filter(|b| b.active);
    let layers = m.players[seat].layers.get(id).copied().unwrap_or(0.);
    let round = m.state.round;
    let buff = |key| buff_params(record, key);
    let catch_up = matches!(
        hook,
        "onActiveBonds"
            | "onRoundStart"
            | "onPrepStart"
            | "onPrepEnd"
            | "onBuy"
            | "onGain"
            | "onSold"
            | "onMerge"
    ) || hook == "onLayers" && ev["bondId"] == id;
    match (id, hook) {
        ("deputShip", "onPrepEnd") => {
            if let Some(state) = active {
                let p = buff("bond_activated_add_layer");
                let add = if state.tier >= 2 {
                    p["more_layer"]
                        .as_f64()
                        .unwrap_or_else(|| number(&p["layer"]))
                } else {
                    number(&p["layer"])
                };
                for b in active_bonds(m, seat) {
                    m.add_layers(seat, &b, add, true, "bond:deputShip");
                }
            }
        }
        ("visiShip", "onPrice") if ev["kind"] == "chess" => {
            let t = counter(m, seat, "bondaddon:visi:disc");
            let p = visi_discount(record);
            let discount = p["discount"].as_f64().unwrap_or(0.);
            let tier2 = !p["layer_list"].is_null();
            let bond = p["bond"]
                .as_str()
                .filter(|id| !id.is_empty())
                .unwrap_or("visiShip");
            if t > 0.
                && discount > 0.
                && (!tier2 && t >= 2. || has_bond(m, seat, &ev["id"], &json!(bond)))
            {
                price_delta(ev, -discount * if tier2 { t } else { 1. });
            }
        }
        ("miraShip", "onRefresh") if active.is_some() && !truthy(&ev["trigger"]) => {
            let force = buff("bond_layer_shop_same_tier");
            if force["layer"].as_f64().is_some_and(|n| layers >= n)
                && let Some(&i) = chess_slots(m, seat).first()
            {
                let lvl = m.players[seat].shop.level;
                let frozen = m.players[seat].shop.slots[i]["frozen"].as_bool();
                if let Some(id) = m.roll_meta_chess(seat, 6, Some(lvl), None, None) {
                    m.set_shop_slot(seat, i, "chess", Some(&id), None, frozen);
                }
            }
            if m.players[seat].shop.free_refreshes <= 0 {
                let p = buff("bond_refresh_shop_next_free");
                let chance = (number(&p["baseprob"]) + number(&p["prob"]) * layers).clamp(0., 1.);
                if m.rng.meta.draw() < chance {
                    m.players[seat].shop.free_refreshes += 1;
                }
            }
        }
        ("skillfulShip", "onRefresh")
            if active.is_some()
                && !truthy(&ev["trigger"])
                && m.players[seat].round.get("refreshes").map_or(0., number) == 1. =>
        {
            let p = buff("bond_layer_refresh_shop_award_equip");
            if layers >= p["layer"].as_f64().unwrap_or(f64::INFINITY) {
                let count = int(&p["count"]).unwrap_or(0).max(0) as usize;
                for slot in m.players[seat]
                    .shop
                    .slots
                    .iter_mut()
                    .filter(|s| s["kind"] == "item" && !truthy(&s["sold"]))
                    .take(count)
                {
                    slot["basePrice"] = json!(number(&p["price"]));
                }
            }
        }
        ("visiShip" | "miraShip", _) if catch_up && active.is_some() => {
            let p = buff("bond_layer_gain_coin");
            let key = if id == "visiShip" {
                "bondaddon:visi:paid"
            } else {
                "bondaddon:mira:paid"
            };
            let step = number(&p["layer"]);
            let value = number(&p["count"]);
            if step > 0. && value > 0. {
                let now = (layers / step).floor();
                let paid = counter(m, seat, key);
                if now > paid {
                    set_counter(m, seat, key, now);
                    let gain = (now - paid) * value;
                    if m.state.is_prep()
                        && counter(m, seat, "bondaddon:prepEndedRound") == f64::from(round)
                    {
                        m.players[seat].pending_funds += gain.trunc();
                    } else {
                        m.players[seat].add_funds(gain);
                    }
                }
            }
            if id == "visiShip" {
                let p = visi_discount(record);
                let n = if p["layer_list"].is_null() {
                    if layers >= p["layer2"].as_f64().unwrap_or(f64::INFINITY) {
                        2.
                    } else if layers >= p["layer1"].as_f64().unwrap_or(f64::INFINITY) {
                        1.
                    } else {
                        0.
                    }
                } else {
                    strings(&p["layer_list"])
                        .filter_map(|s| s.parse::<f64>().ok())
                        .filter(|&n| layers >= n)
                        .count() as f64
                };
                if n > counter(m, seat, "bondaddon:visi:disc") {
                    set_counter(m, seat, "bondaddon:visi:disc", n);
                }
            }
        }
        ("victoriaShip" | "kjeragShip", _) if catch_up && active.is_some() => {
            let key = "bond_layer_added_reward_equip";
            let mut p = buff(key);
            if p.is_null() && id == "kjeragShip" {
                p = record["effectId"]
                    .as_str()
                    .and_then(|id| gd.effect(id))
                    .map_or(Value::Null, |r| buff_params(r, key));
            }
            let step = number(&p["layer"]).floor();
            if step <= 0. {
                return false;
            }
            let due = (layers / step).floor();
            let key = if id == "victoriaShip" {
                "bond:victoria:hammers"
            } else {
                "bond:kjerag:ice"
            };
            let source = format!("bond:{id}");
            let count = int(&p["count"]).unwrap_or(1).clamp(0, 32);
            for _ in 0..100 {
                let paid = counter(m, seat, key);
                if paid >= due {
                    break;
                }
                set_counter(m, seat, key, paid + 1.);
                for _ in 0..count {
                    if let Some(id) = m.roll_item_id(p["pool"].as_str(), None, 6, 6, &[]) {
                        grant_item(m, seat, &id, &source);
                    }
                }
            }
        }
        _ => return false,
    }
    true
}
