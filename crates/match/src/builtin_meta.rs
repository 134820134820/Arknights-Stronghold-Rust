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

const ITEM_KEYS: &[&str] = &[
    "equip_destory_gain_random_coin",
    "gain_coin_when_round_start",
    "use_equip_upgrade_char",
    "equip_round_start_upgrade_char",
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

fn most_bond_mate(m: &mut Match, seat: usize, bonds: &[String]) -> Option<usize> {
    for i in 0..m.players.len() {
        if i != seat && m.players[i].alive {
            m.lineup(i);
        }
    }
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
    let best = scores.iter().map(|(_, n)| *n).max()?;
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

/// General events handled below by already equipped items. onEquip goes directly to its item.
pub(crate) fn equipped_items_listen(hook: &str) -> bool {
    matches!(
        hook,
        "onRoundStart" | "onSold" | "onBattleResult" | "onPrepEnd"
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
    let bonds_of = |m: &Match, p: &Piece| piece_bonds(&gd, &m.players[seat], p);
    let source = format!(
        "item:{}",
        item_key(rec["effectRef"].as_str().unwrap_or(&piece.id))
    );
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
            ("use_equip_bond_layer","onEquip") => if let Some(p) = holder {
                for b in bonds_of(m,p) { m.add_layers(seat,&b,f64::from(default("layer",3)),false,"item"); }
            },
            ("use_equip_take_shop","onEquip") => {
                // The slot empties when its operator is gained; one that cannot be gained (no copy left) stays and
                // another slot is drawn.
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
            ("use_equip_next_gold","onEquip") => m.players[seat].pending_funds += f64::from(count(2).max(0)),
            ("equip_use_deploy","onEquip") => {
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
            ("use_equip_reward_same_tier","onEquip") => if let Some(p) = holder {
                let base = gd.base_id_of(&p.id);
                let id = if m.players[seat].all_chess().iter().filter(|q| !gd.is_golden(&q.id) && gd.base_id_of(&q.id) == base).count() >= 2 { Some(base.into_owned()) }
                    else { m.roll_meta_chess_options(seat,6,Some(gd.tier_of(&p.id)),None,None,true,&[]) };
                if let Some(id) = id { m.grant_chess(seat,&id,&source,false,false); }
            },
            ("use_equip_spe_goods_first_bond","onEquip") => if let Some(p) = holder {
                let mut bonds = bonds_of(m,p);
                bonds.truncate(1);
                let picks = Some(default("select_count",1).max(1));
                let mut ids = vec![];
                for _ in 0..default("option_count",3).max(1) {
                    if let Some(id) = roll_same_bond(m,seat,&bonds,level,&ids) { ids.push(id); }
                }
                m.push_reward_offer(seat,"item",None,Some(&ids),label,picks);
            },
            ("equip_tier_recr_gift","onEquip") => if let Some(p) = holder {
                if m.players[seat].chess(&gd,&p.id).is_some_and(|r| r["isDiy"] == true || r["diyFor"].is_string()) {
                    error(ev,"diy");
                } else {
                    let bonds = bonds_of(m,p);
                    m.destroy_piece(seat,p.uid);
                    let tier = gd.tier_of(&p.id);
                    let mut ids = vec![];
                    for _ in 0..default("refresh_cnt",2).max(1) {
                        if let Some(id) = (1..=tier).rev().find_map(|t| m.roll_meta_chess(seat,6,Some(t),None,Some(&|x| !ids.iter().any(|id| id == x)))) { ids.push(id); }
                    }
                    m.push_reward_offer(seat,"item",Some(tier),Some(&ids),label,Some(default("choice_cnt",1).max(1)));
                    if let Some(to) = most_bond_mate(m,seat,&bonds) {
                        let to_id = m.players[to].player_id.clone();
                        m.players[seat].effects.push(json!({"id":format!("gift:{}",piece.uid),"key":"effect:builtin_gift","hidden":true,"battle":false,"iconKind":"choice",
                            "params":{"toPlayerId":to_id,"chessId":p.id,"bonds":bonds}}));
                    }
                }
            },
            ("equip_destory_first_bond_char","onEquip") => if let Some(p) = holder {
                if let Some(first) = bonds_of(m,p).first() {
                    let self_base = gd.base_id_of(&p.id).into_owned();
                    for _ in 0..count(1).max(1) {
                        let not_self = |id: &str| gd.base_id_of(id) != self_base.as_str();
                        let rolled = m
                            .roll_meta_chess_options(seat,level,None,Some(first),Some(&not_self),false,&[self_base.as_str()])
                            .or_else(|| m.roll_meta_chess_options(seat,level,None,Some(first),None,false,&[self_base.as_str()]));
                        if let Some(id) = rolled {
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
                // It counts as a refresh by the player, the first of the round included.
                m.after_refresh(seat, true, 0.);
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

// Adds match-wide information, such as the teammates, to the battle input.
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
    let bands: Vec<_> = std::iter::once(ps)
        .chain(teammates.iter().copied())
        .filter_map(|p| p.band_id.as_deref())
        .collect();
    let hand: Vec<_> = ps
        .hand
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let p = p.as_ref().filter(|p| p.kind == PieceKind::Chess)?;
            let position = ps
                .chess(&m.gd, &p.id)
                .and_then(|r| r["position"].as_str())
                .filter(|v| !v.is_empty())
                .map(str::to_uppercase);
            Some(json!({"slot":i,"id":p.id,"bonds":piece_bonds(&m.gd,ps,p),"position":position}))
        })
        .collect();
    let stats: serde_json::Map<_, _> = ["refreshes", "buys", "sells", "spent", "gainedChess"]
        .into_iter()
        .map(|k| {
            (
                k.to_owned(),
                json!(ps.round.get(k).map_or(0., number) as i32),
            )
        })
        .collect();
    let global = ev["input"]["contentInfo"]["globalMapEffects"].take();
    ev["input"]["contentInfo"] = json!({"round":m.state.round,"kind":ev["kind"],"shopLevel":ps.shop.level,"funds":ps.funds,
        "handUnits":ps.hand.iter().flatten().count(),"handChess":hand.len(),"handPieces":hand,"roundStats":stats,
        "matchBands":bands,"teammates":teammates.iter().map(|p| json!({"playerId":p.player_id,"bandId":p.band_id})).collect::<Vec<_>>()});
    let commands = m.map_commands();
    if !commands.is_empty() {
        ev["input"]["contentInfo"]["mapCommands"] = json!(commands);
    }
    if !global.is_null() {
        ev["input"]["contentInfo"]["globalMapEffects"] = global;
    }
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
                        most_bond_mate(m, seat, &bonds)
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
            copied_from,
        } => garrison_event(m, seat, hook, record, piece, copied_from, ev),
        EffectSource::Band(id) => band_event(m, seat, hook, id, ev),
        EffectSource::Bond(id) => bond_event(m, seat, hook, id, ev),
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

fn active_bonds(m: &mut Match, seat: usize) -> Vec<String> {
    let gd = m.gd.clone();
    let ps = m.lineup(seat);
    gd.bond_ids
        .iter()
        .filter(|&id| ps.bonds.get(id).is_some_and(|b| b.active))
        .cloned()
        .collect()
}

fn piece_tile(m: &mut Match, seat: usize, uid: u64) -> Option<(i32, i32)> {
    m.lineup(seat)
        .board
        .iter()
        .find(|(_, p)| p.uid == uid)
        .and_then(|(k, _)| crate::board::parse_key(k))
}

fn offset_piece(m: &mut Match, seat: usize, p: &Piece, steps: i32) -> Option<Piece> {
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
    let bonds = |m: &Match, p: &Piece| piece_bonds(&gd, &m.players[seat], p);
    let add = |m: &mut Match, bonds: &[&str], amount: f64, active| {
        for b in bonds {
            m.add_layers(seat, b, amount, active, &source);
        }
    };
    let listed: Vec<_> = strings(&bs["bond"]).collect();
    let same_row = if bs["conditionkey"] == "character_same_row" || bs["add_method"] == "same_row" {
        piece_tile(m, seat, p.uid).map_or(0., |(r, _)| {
            m.players[seat]
                .board
                .iter()
                .filter(|(k, q)| {
                    q.kind == PieceKind::Chess
                        && crate::board::parse_key(k).is_some_and(|(rr, _)| r == rr)
                })
                .count() as f64
        })
    } else {
        0.
    };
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
        "SERVER_ADD_BOND" => {
            if row_ok {
                add(m, &listed, count, require);
            }
        }
        "SERVER_ADD_BOND_CHESS_ALL" => {
            for b in bonds(m, &p) {
                m.add_layers(seat, &b, count, require, &source);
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
                        let ps = m.lineup(seat);
                        let tiers: std::collections::BTreeSet<_> = ps
                            .board
                            .iter()
                            .filter(|(_, p)| {
                                p.kind == PieceKind::Chess
                                    && piece_bonds(&gd, ps, p).iter().any(|id| id == b)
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
        "SERVER_ADD_BOND_ACTIVATED_MOST_LAYER" => {
            let active = active_bonds(m, seat);
            let ps = &m.players[seat];
            // noStack bonds never count as the active bond with the most layers.
            let best = active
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
                m.add_layers(seat, &b, count, true, &source);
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
            if piece_tile(m, seat, p.uid).is_some() {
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
        "SERVER_GAIN_RANDOM_EQUIP" | "SERVER_POOL_EQUIP" => {
            // One item per row when the blackboard has no count.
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
                let ps = m.lineup(seat);
                let mut best = vec![];
                let mut count = 0;
                for id in &gd.bond_ids {
                    // Counting-only bonds (绝技) have no member operators: every trigger compares member bonds.
                    if gd
                        .bond(id)
                        .is_some_and(|r| r["countMode"] == "BOARD_ALL_CHESS")
                    {
                        continue;
                    }
                    let n = ps.bonds.get(id).map_or(0, |b| b.count);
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
        "SERVER_ONCE_GOLD" => m.players[seat].pending_funds += count.trunc().max(0.),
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
        | "SERVER_FRONT_SAME_EFFECT_PREP_FIN" => {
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
                    let ps = m.lineup(seat);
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
                let event = "SERVER_PREP_FIN";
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
            if (fixed || piece_tile(m, seat, p.uid).is_some())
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
            if piece_tile(m, seat, p.uid).is_some() {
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
                        let _ = ps.stow(item, m.state.is_prep(), Default::default());
                        m.recompute_player(seat);
                    }
                }
            }
        }
        "SERVER_ADD_BOND_UPGRADE_LAYER" | "SERVER_GAIN_FREE_REFRESH_UPGRADE_COUNT" => {
            // The normal and elite copies of an operator share this progress.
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
            let ps = m.lineup(seat);
            let sum = ps
                .board
                .iter()
                .filter(|(_, p)| p.kind == PieceKind::Chess)
                .map(|(_, p)| ps.sell_price_of(&gd, p))
                .sum::<f64>();
            add(m, &listed, cap(sum * multi), require);
        }
        "SERVER_ADD_BOND_BOARD_EQUIP_CHAR" => {
            let pieces = m
                .lineup(seat)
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

fn band_price(key: &str) -> bool {
    key == "round_buy_bond_char_price"
}

// Whether anything may change this slot's price; price_of then works it out
// on the isolated scratch match.
pub(crate) fn needs_price_hook(m: &Match, seat: usize, slot: &Value) -> bool {
    let ps = &m.players[seat];
    let gd = &m.gd;
    if slot["kind"] == "item" {
        return !ps.command_discounts.is_empty();
    }
    if slot["kind"] != "chess" {
        return true;
    }
    let band = crate::band_commands::command_skill(gd, ps)
        .or_else(|| ps.band_id.as_deref().and_then(|id| gd.band(id)));
    counter(m, seat, "bondaddon:visi:disc") > 0.
        || band.is_some_and(|b| {
            array(&b["buffs"])
                .iter()
                .any(|buff| band_price(buff["key"].as_str().unwrap_or_default()))
        })
        || ps
            .chess(gd, slot["id"].as_str().unwrap_or_default())
            .is_some_and(|rec| {
                array(&rec["garrisonIds"])
                    .iter()
                    .filter_map(Value::as_str)
                    .filter_map(|id| gd.garrison(id))
                    .any(|g| garrison_runs(g, "onPrice"))
            })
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
        let times = |k, d| n(k, d).clamp(1, 32); // counts come from the season data
        let round = m.state.round;
        let level = m.players[seat].shop.level.max(1);
        let bond = p["bond"].as_str();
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
                        for bond in piece_bonds(&gd, &m.players[seat], p) {
                            m.add_layers(seat, &bond, f64::from(amount), true, "band");
                        }
                    }
                }
            }
            ("preparation_start_gain_chess_from_round", "onPrepStart") => {
                for p in &params {
                    if int(&p["round"]) == Some(round)
                        && let Some(id) = p["chess"].as_str()
                    {
                        for _ in 0..int(&p["count"]).unwrap_or(1).clamp(1, 32) {
                            grant_band(m, seat, id, false);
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
            ("shop_up_bond_refresh_once", "onLevelUp") => {
                if strings(&p["lvlist"])
                    .filter_map(|s| s.parse::<i32>().ok())
                    .any(|lv| ev["level"] == lv)
                {
                    bump(&mut m.players[seat].counters, "band:pepe:special", 1.);
                }
            }
            ("shop_up_bond_refresh_once", "onRefresh") => {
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
                        let id = m.roll_meta_chess(seat, level, None, bond, None);
                        if let Some(id) = id {
                            grant_band(m, seat, &id, true);
                        }
                    }
                }
            }
            (key, "onPrice") if band_price(key) => {
                if ev["kind"] == "chess"
                    && has_bond(m, seat, &ev["id"], &p["bond"])
                    && counter(m, seat, "band:sciurus:r") != f64::from(round)
                {
                    ev["price"] = json!(number(&ev["price"]).min(f64::from(n("price", 1))).max(0.));
                }
            }
            (key, "onBuy") if band_price(key) => {
                if ev["kind"] == "chess" && has_bond(m, seat, &ev["slot"]["id"], &p["bond"]) {
                    set_counter(m, seat, "band:sciurus:r", f64::from(round));
                }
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
            ("buy_bond_char_gain_coin", "onBuy") => {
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
                let total = m.players[seat].round.get("refreshes").map_or(0., number);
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
    buff_params(record, "bond_goods_disc_tier2")
}

/// If the player has a pending Pepe special bond refresh (`band:pepe:special > 0`),
/// return the active command skill's configured special price (0 for `aceffect_band_29`),
/// falling back to `ps.band_id` identically to `band_event`.
pub(crate) fn special_refresh_price(m: &Match, seat: usize) -> Option<f64> {
    if counter(m, seat, "band:pepe:special") <= 0. {
        return None;
    }
    let ps = &m.players[seat];
    let band_id = ps.band_id.as_deref()?;
    let band = m.gd.band(band_id).unwrap_or(&Value::Null);
    let skill = crate::band_commands::command_skill(&m.gd, ps).unwrap_or(band);
    array(&skill["buffs"]).iter().find_map(|b| {
        matches!(
            b["key"].as_str(),
            Some("up_shop_next_refresh_must_present_bond_char" | "shop_up_bond_refresh_once")
        )
        .then(|| {
            let p = crate::band_commands::params_of(b);
            p.get("price")
                .map(number)
                .filter(|n| n.is_finite())
                .or_else(|| b["p"]["price"].as_f64())
                .unwrap_or(0.)
                .max(0.)
        })
    })
}

/// Apply Miracle (`miraShip`) 100-layer same-tier pity slot replacement while protecting
/// the first `protected` chess slots (e.g., slots explicitly overwritten by a command refresh).
pub(crate) fn apply_miracle_same_tier_pity_after(m: &mut Match, seat: usize, protected: usize) {
    let gd = m.gd.clone();
    let Some(record) = gd.bond("miraShip") else {
        return;
    };
    let active = m.players[seat].bonds.get("miraShip").is_some_and(|b| b.active);
    if !active {
        return;
    }
    let layers = m.players[seat].layers.get("miraShip").copied().unwrap_or(0.);
    let force = buff_params(record, "bond_layer_shop_same_tier");
    if !force["layer"].as_f64().is_some_and(|n| layers >= n) {
        return;
    }
    let lvl = m.players[seat].shop.level;
    let slots = chess_slots(m, seat);
    if protected > 0
        && slots.iter().any(|&i| {
            m.players[seat].shop.slots[i]["id"]
                .as_str()
                .is_some_and(|id| gd.tier_of(id) == lvl)
        })
    {
        return;
    }
    if let Some(&i) = slots.get(protected) {
        let frozen = m.players[seat].shop.slots[i]["frozen"].as_bool();
        if let Some(id) = m.roll_meta_chess(seat, 6, Some(lvl), None, None) {
            m.set_shop_slot(seat, i, "chess", Some(&id), None, frozen);
        }
    }
}

/// How many price cuts of visiShip this many layers have reached.
fn visi_cuts(record: &Value, layers: f64) -> f64 {
    strings(&visi_discount(record)["layer_list"])
        .filter_map(|s| s.parse::<f64>().ok())
        .filter(|&n| layers >= n)
        .count() as f64
}

/// The reward a bond pays out once per layer step, and the counter of steps paid.
fn layer_reward(gd: &GameData, id: &str) -> Option<(&'static str, Value)> {
    let record = gd.bond(id)?;
    let gear = "bond_layer_added_reward_equip";
    let (key, p) = match id {
        "visiShip" => (
            "bondaddon:visi:paid",
            buff_params(record, "bond_layer_gain_coin"),
        ),
        "miraShip" => (
            "bondaddon:mira:paid",
            buff_params(record, "bond_layer_gain_coin"),
        ),
        "victoriaShip" => ("bond:victoria:hammers", buff_params(record, gear)),
        "kjeragShip" => {
            let mut p = buff_params(record, gear);
            if p.is_null() {
                p = record["effectId"]
                    .as_str()
                    .and_then(|id| gd.effect(id))
                    .map_or(Value::Null, |r| buff_params(r, gear));
            }
            ("bond:kjerag:ice", p)
        }
        _ => return None,
    };
    (number(&p["layer"]) >= 1.).then_some((key, p))
}

/// 维多利亚 and 谢拉格 owe one piece of gear per layer step, paid while they are active.
fn gear_steps(m: &Match, seat: usize, id: &str) -> Option<(&'static str, Value, f64)> {
    if !matches!(id, "victoriaShip" | "kjeragShip") {
        return None;
    }
    let (key, p) = layer_reward(&m.gd, id)?;
    let layers = m.players[seat].layers.get(id).copied().unwrap_or(0.);
    let due = (layers / number(&p["layer"]).floor()).floor();
    Some((key, p, due))
}

pub(crate) fn gear_due(m: &Match, seat: usize, id: &str) -> f64 {
    gear_steps(m, seat, id).map_or(0., |(_, _, due)| due)
}

impl Match {
    /// An active bond pays a layer step the moment it is reached, so the layers in a view are already paid for. In
    /// the first view of a match `inactive` bonds count too.
    pub fn settle_observed_layer_rewards(&mut self, seat: usize, inactive: bool) {
        let gd = self.gd.clone();
        for id in ["visiShip", "miraShip", "victoriaShip", "kjeragShip"] {
            let ps = &self.players[seat];
            if !inactive && !ps.bonds.get(id).is_some_and(|b| b.active) {
                continue;
            }
            let layers = ps.layers.get(id).copied().unwrap_or(0.);
            let mut raise = |key, n: f64| {
                if n > counter(self, seat, key) {
                    set_counter(self, seat, key, n);
                }
            };
            if let Some((key, p)) = layer_reward(&gd, id) {
                raise(key, (layers / number(&p["layer"]).floor()).floor());
            }
            if id == "visiShip"
                && let Some(record) = gd.bond(id)
            {
                raise("bondaddon:visi:disc", visi_cuts(record, layers));
            }
        }
    }
}

/// Miracle (miraShip): new shop goods may make the next refresh free, whether the player refreshed or the round
/// start replaced them.
pub(crate) fn roll_next_refresh_free(m: &mut Match, seat: usize) {
    let ps = &m.players[seat];
    if ps.shop.free_refreshes > 0 || !ps.bonds.get("miraShip").is_some_and(|b| b.active) {
        return;
    }
    let layers = ps.layers.get("miraShip").copied().unwrap_or(0.);
    let record = m.gd.bond("miraShip").unwrap_or(&Value::Null);
    let p = buff_params(record, "bond_refresh_shop_next_free");
    let chance = (number(&p["baseprob"]) + number(&p["prob"]) * layers).clamp(0., 1.);
    if m.rng.meta.draw() < chance {
        m.players[seat].shop.free_refreshes += 1;
    }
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
            let bond = p["bond"]
                .as_str()
                .filter(|id| !id.is_empty())
                .unwrap_or("visiShip");
            if t > 0. && discount > 0. && has_bond(m, seat, &ev["id"], &json!(bond)) {
                price_delta(ev, -discount * t);
            }
        }
        ("miraShip", "onRefresh") if active.is_some() && !truthy(&ev["trigger"]) => {
            apply_miracle_same_tier_pity_after(m, seat, 0);
            roll_next_refresh_free(m, seat);
        }
        ("visiShip" | "miraShip", _) if catch_up && active.is_some() => {
            if let Some((key, p)) = layer_reward(&gd, id) {
                let step = number(&p["layer"]);
                let value = number(&p["count"]);
                let now = (layers / step).floor();
                let paid = counter(m, seat, key);
                if now > paid && value > 0. {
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
                let n = visi_cuts(record, layers);
                if n > counter(m, seat, "bondaddon:visi:disc") {
                    set_counter(m, seat, "bondaddon:visi:disc", n);
                }
            }
        }
        ("victoriaShip" | "kjeragShip", _) if catch_up && active.is_some() => {
            let Some((key, p, due)) = gear_steps(m, seat, id) else {
                return false;
            };
            if counter(m, seat, key) < due {
                m.lineup(seat);
            }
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
