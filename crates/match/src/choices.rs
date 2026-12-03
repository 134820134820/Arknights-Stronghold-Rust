use crate::{
    array, entries,
    gamedata::GameData,
    int,
    match_state::{Match, MatchEvent, Phase},
    number, pick,
    player::{
        acquire::ItemGain,
        economy::{BAD_TARGET, SOLD_OUT},
        placement::{MoveError, MoveResult},
    },
    player_state::PieceKind,
    shuffle, truthy,
    waves::weighted_pick,
};
use serde_json::{Value, json};
use simcore_model::rng::Rng;

pub fn is_multi_round_bounty(c: &Value) -> bool {
    c["multiRound"] == true || number(&c["rounds"]) >= 90.
}

pub fn bounty_battles(c: &Value) -> i32 {
    let n = number(&c["rounds"]);
    (if n.is_finite() && n.fract() == 0. {
        n as i32
    } else {
        1
    })
    .clamp(1, 99)
}

pub fn bounty_card(gd: &GameData, c: &Value) -> Value {
    let desc_raw = c["effectId"]
        .as_str()
        .and_then(|id| gd.effect(id))
        .and_then(|r| r.get("descRaw"))
        .filter(|v| truthy(v));
    json!({"kind":"bounty","id":c["effectId"],"name":c["name"],"desc":c["desc"].as_str().unwrap_or_default(),
        "descRaw":desc_raw,"tier":c["tier"],"coin":c["coin"],"payout":c["payout"],"rounds":bounty_battles(c),
        "enemyKey":c["enemyKey"],"count":c["count"]})
}

pub fn tactic_card(c: &Value) -> Value {
    json!({"kind":"tactic","id":c["effectId"],"name":c["name"],"desc":c["desc"].as_str().unwrap_or_default(),
        "tier":null,"team":truthy(&c["team"]),"tacticKind":c["kind"]})
}

fn item_card(gd: &GameData, id: &str) -> Value {
    let r = gd.item(id).unwrap_or(&Value::Null);
    json!({"kind":"item","id":id,"name":r["name"].as_str().unwrap_or(id),"desc":r["desc"].as_str().unwrap_or_default(),"tier":int(&r["tier"]).unwrap_or(1),"price":0})
}

pub fn reinforcement_bond<'a>(gd: &'a GameData, effect_id: &str) -> Option<&'a str> {
    array(&gd.effect(effect_id)?["buffs"])
        .iter()
        .find(|b| b["key"] == "single_special_choice_gain_bond_chess")?["bbStr"]["bond"]
        .as_str()
}

pub fn card_target_bonds<'a>(gd: &'a GameData, effect_id: &str) -> Option<Vec<&'a str>> {
    let mut out = vec![];
    for b in array(&gd.effect(effect_id)?["buffs"])
        .iter()
        .filter(|b| !b.is_null())
    {
        match b["key"].as_str() {
            Some("single_special_choice_gain_bond_chess") => out.push(b["bbStr"]["bond"].as_str()?),
            Some("global_special_choice_bond_addlayer") => {
                out.extend(bond_list(&b["bbStr"]["bond_list"]))
            }
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

fn bond_list(data: &Value) -> impl Iterator<Item = &str> {
    data.as_str()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
}

fn eligible_items(gd: &GameData, lo: i32, hi: i32) -> Vec<&str> {
    (lo..=hi)
        .flat_map(|tier| {
            gd.shop_items_by_tier
                .get(&tier)
                .into_iter()
                .flatten()
                .map(String::as_str)
        })
        .collect()
}

fn schedule_for(gd: &GameData, round: i32) -> Value {
    let mut row = gd.choices()["schedule"][gd.mode_id()]["rounds"][round.to_string()].clone();
    if row.is_null() {
        return json!({"families":[{"family":"supply","weight":1}],"cards":if gd.is_solo(){3}else{6},"supplyTiers":[1,(1+round.div_euclid(3)).min(6)]});
    }
    if gd.mode_id() == "mode_multi_funny" && round == 9 && gd.config()["season"] == "act3autochess"
    {
        let mut families = array(&row["families"]).to_vec();
        if !families.iter().any(|f| f["family"] == "bounty") {
            let weight = families
                .iter()
                .find(|f| f["family"] == "supply")
                .map_or(json!(1), |f| f["weight"].clone());
            families.push(json!({"family":"bounty","weight":weight}));
            row["families"] = json!(families);
            row["bountyDraft"] = json!("training");
            row["supplyTiers"] = json!([1, 6]);
        }
    }
    row
}

pub fn bounty_draft_kind(round: i32) -> &'static str {
    if round < 8 {
        "initial"
    } else if round < 11 {
        "boss"
    } else {
        "hunter"
    }
}

pub fn draft_bounty(c: &Value, kind: Option<&str>) -> bool {
    !c.is_null()
        && kind.is_none_or(|k| c["draftPool"].as_str().is_none_or(|p| p == k))
        && c["draft"].as_bool().unwrap_or(c["payout"] != "perfect")
}

fn initial_rule_set<'a>(rng: &mut Rng, rule: &Value, all: &[&'a Value]) -> Vec<&'a Value> {
    let mut out: Vec<&Value> = vec![];
    let per = int(&rule["perSeries"]).unwrap_or(1).max(0) as usize;
    let prefer = array(&rule["prefer"]);
    let series = array(&rule["series"]);
    let mut tiers = array(&rule["tiers"]).to_vec();
    shuffle(rng, &mut tiers);
    tiers.sort_by_key(|tier| {
        !all.iter()
            .any(|c| &c["tier"] == tier && prefer.contains(&c["effectId"]))
    });
    for tier in tiers {
        let possible: Vec<_> = all
            .iter()
            .copied()
            .filter(|c| {
                !out.contains(c)
                    && c["tier"] == tier
                    && series.contains(&c["series"])
                    && out
                        .iter()
                        .filter(|old| old["series"] == c["series"])
                        .count()
                        < per
            })
            .collect();
        let preferred: Vec<_> = possible
            .iter()
            .copied()
            .filter(|c| prefer.contains(&c["effectId"]))
            .collect();
        if let Some(&card) = pick(
            rng,
            if preferred.is_empty() {
                &possible
            } else {
                &preferred
            },
        ) {
            out.push(card);
        }
    }
    out
}

fn hunter_fill<'a>(
    rng: &mut Rng,
    rule: &Value,
    size: usize,
    mut out: Vec<&'a Value>,
    by_id: &impl Fn(&Value) -> Option<&'a Value>,
) -> Vec<&'a Value> {
    let giants: Vec<_> = array(&rule["giants"]).iter().filter_map(by_id).collect();
    let one_per = array(&rule["onePerSeries"]);
    let max16 = int(&rule["maxSeries16"]).unwrap_or(2).max(0) as usize;
    if out.len() < size
        && !out.iter().any(|c| giants.contains(c))
        && let Some(&g) = pick(rng, &giants)
    {
        out.push(g);
    }
    let mut cards: Vec<_> = array(&rule["cards"]).iter().filter_map(by_id).collect();
    shuffle(rng, &mut cards);
    for c in cards {
        if out.len() >= size {
            break;
        }
        let series = &c["series"];
        if out.contains(&c) {
            continue;
        }
        let fits = if one_per.contains(series) {
            !out.iter().any(|x| x["series"] == *series)
        } else {
            *series != 16
                || out
                    .iter()
                    .filter(|x| x["series"] == 16 && !giants.contains(x))
                    .count()
                    < max16
        };
        if fits {
            out.push(c);
        }
    }
    out
}

fn draw_weighted<'a>(
    rng: &mut Rng,
    list: Vec<&'a Value>,
    weights: &[f64],
    count: usize,
) -> Vec<&'a Value> {
    let mut list: Vec<_> = list
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let w = weights
                .get(i)
                .copied()
                .filter(|w| *w != 0. && !w.is_nan())
                .unwrap_or(1.);
            (c, w.max(0.))
        })
        .collect();
    let mut out = vec![];
    while out.len() < count && !list.is_empty() {
        let Some(&card) = weighted_pick(rng, &list) else {
            break;
        };
        out.push(card);
        list.remove(list.iter().position(|(c, _)| *c == card).unwrap());
    }
    out
}

fn structured_bounty<'a>(
    rng: &mut Rng,
    kind: &str,
    spec: &Value,
    eligible: &[&'a Value],
) -> Vec<&'a Value> {
    let count = int(&spec["count"]).unwrap_or(6).max(0) as usize;
    let groups = array(&spec["groups"]);
    let by_id = |id: &Value| eligible.iter().copied().find(|c| c["effectId"] == *id);
    let rule = &spec["rule"];
    let group = if spec["pick"] == "seen" {
        let pairs: Vec<_> = groups
            .iter()
            .map(|g| {
                (
                    g,
                    array(&g["seen"])
                        .iter()
                        .filter(|n| int(n).is_some())
                        .count()
                        .max(1) as f64,
                )
            })
            .collect();
        weighted_pick(rng, &pairs).copied()
    } else {
        let slots = groups
            .len()
            .max(int(&spec["slots"]).unwrap_or(0).max(0) as usize);
        let i = if slots == 0 {
            0
        } else {
            (rng.draw() * slots as f64) as usize
        };
        groups.get(i)
    };
    let mut weights = vec![];
    let list = if let Some(g) = group {
        let mut list = vec![];
        for (i, id) in array(&g["cards"]).iter().enumerate() {
            if let Some(card) = by_id(id) {
                list.push(card);
                weights.push(g["weights"][i].as_f64().unwrap_or(1.));
            }
        }
        if kind == "hunter" && number(&g["open"]) > 0. {
            hunter_fill(
                rng,
                rule,
                list.len() + number(&g["open"]) as usize,
                list,
                &by_id,
            )
        } else {
            list
        }
    } else if kind == "initial" {
        initial_rule_set(rng, rule, eligible)
    } else if kind == "hunter" {
        hunter_fill(
            rng,
            rule,
            int(&rule["size"]).unwrap_or(7).max(0) as usize,
            vec![],
            &by_id,
        )
    } else {
        vec![]
    };
    draw_weighted(rng, list, &weights, count)
}

fn bounty_draft_cards(
    gd: &GameData,
    rng: &mut Rng,
    n: usize,
    sch: &Value,
    round: i32,
) -> Vec<Value> {
    let kind = sch["bountyDraft"]
        .as_str()
        .unwrap_or_else(|| bounty_draft_kind(round));
    let all = array(&gd.choices()["cards"]["bounty"]);
    let enemy = |c: &Value| {
        c["enemyKey"]
            .as_str()
            .is_some_and(|id| gd.enemy(id).is_some())
    };
    if kind == "training" {
        let pool: Vec<_> = all
            .iter()
            .filter(|c| {
                c["payout"] == "perfect"
                    && !c["series"].is_null()
                    && enemy(c)
                    && c["enemyKey"]
                        .as_str()
                        .is_some_and(|id| !gd.inactive_enemies.contains(id))
            })
            .collect();
        return (0..n)
            .filter_map(|_| pick(rng, &pool).map(|c| bounty_card(gd, c)))
            .collect();
    }
    let mut eligible: Vec<_> = all
        .iter()
        .filter(|c| draft_bounty(c, Some(kind)) && enemy(c))
        .collect();
    let spec = &gd.choices()["bountyDrafts"][kind];
    let mut out = if spec.is_object() {
        structured_bounty(rng, kind, spec, &eligible)
    } else {
        vec![]
    };
    if out.len() < n {
        shuffle(rng, &mut eligible);
        for c in eligible {
            if out.len() == n {
                break;
            }
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    shuffle(rng, &mut out);
    out.into_iter()
        .take(n)
        .map(|c| bounty_card(gd, c))
        .collect()
}

pub fn shop_draft_cards(
    gd: &GameData,
    rng: &mut Rng,
    n: usize,
    round: i32,
    available: impl Fn(&str) -> bool,
) -> Option<Vec<Value>> {
    let spec = &gd.choices()["shopDraft"];
    let slots: Vec<_> = array(&spec["slots"])
        .iter()
        .filter(|v| v.is_object())
        .collect();
    if slots.is_empty()
        || spec["rounds"].is_array() && !array(&spec["rounds"]).contains(&json!(round))
    {
        return None;
    }
    let coin = spec["coin"].as_str().filter(|id| gd.item(id).is_some());
    let mut out = vec![];
    for slot in slots {
        // JS Object.entries enumerates integer keys first even when coin occurs earlier in the source file.
        let mut kinds: Vec<_> = entries(slot)
            .filter(|(k, _)| k.parse::<i32>().is_ok() || k.as_str() == "coin" && coin.is_some())
            .map(|(k, w)| (k.as_str(), number(w)))
            .collect();
        kinds.sort_by_key(|(k, _)| k.parse::<u32>().ok().unwrap_or(u32::MAX));
        let Some(&kind) = weighted_pick(rng, &kinds) else {
            continue;
        };
        let list = if kind == "coin" {
            coin.into_iter().collect()
        } else {
            let tier = kind.parse::<i32>().unwrap_or(1);
            (1..=tier)
                .rev()
                .find_map(|k| {
                    let list: Vec<_> = eligible_items(gd, k, k)
                        .into_iter()
                        .filter(|id| available(id))
                        .collect();
                    (!list.is_empty()).then_some(list)
                })
                .unwrap_or_else(|| {
                    eligible_items(gd, 1, 6)
                        .into_iter()
                        .filter(|id| available(id))
                        .collect()
                })
        };
        let pairs: Vec<_> = list
            .into_iter()
            .map(|id| (id, spec["itemWeights"].get(id).map_or(1., number)))
            .collect();
        if let Some(&id) = weighted_pick(rng, &pairs) {
            out.push(item_card(gd, id));
        }
    }
    shuffle(rng, &mut out);
    out.truncate(n);
    Some(out)
}

pub fn tactic_draft_cards(
    gd: &GameData,
    rng: &mut Rng,
    n: usize,
    stage: Option<&str>,
    round: i32,
    bond_available: impl Fn(&str) -> bool,
) -> Vec<Value> {
    let list: Vec<_> = array(&gd.choices()["cards"]["tactic"])
        .iter()
        .filter(|c| {
            (c["kind"] != "terrain" || stage.is_some_and(|s| c["stageId"] == s))
                && c["effectId"].as_str().is_some_and(|id| {
                    gd.effect(id).is_some()
                        && card_target_bonds(gd, id)
                            .is_none_or(|ids| ids.into_iter().any(&bond_available))
                })
        })
        .collect();
    let spec = &gd.choices()["tacticDraft"];
    let official = spec.is_object()
        && (!spec["rounds"].is_array() || array(&spec["rounds"]).contains(&json!(round)));
    let kinds = array(&spec["kinds"]);
    let specific: Vec<_> = if official {
        list.iter()
            .copied()
            .filter(|c| kinds.contains(&c["kind"]))
            .collect()
    } else {
        vec![]
    };
    let pairs: Vec<_> = (if specific.is_empty() { list } else { specific })
        .into_iter()
        .map(|c| {
            let w = if official {
                spec["weights"]
                    .get(c["effectId"].as_str().unwrap_or_default())
                    .map_or(1., number)
            } else {
                1.
            };
            (c, w)
        })
        .collect();
    (0..n)
        .filter_map(|_| weighted_pick(rng, &pairs).map(|c| tactic_card(c)))
        .collect()
}

pub fn generate_draft(
    gd: &GameData,
    rng: &mut Rng,
    round: i32,
    stage: Option<&str>,
    bond_available: impl Fn(&str) -> bool,
    item_available: impl Fn(&str) -> bool,
) -> Option<Value> {
    let sch = schedule_for(gd, round);
    let mut families: Vec<_> = array(&sch["families"])
        .iter()
        .filter_map(|f| Some((f["family"].as_str()?, number(&f["weight"]))))
        .collect();
    if families.is_empty() {
        families.push(("supply", 1.));
    }
    let mut family = weighted_pick(rng, &families).copied().unwrap_or("supply");
    let n = int(&sch["cards"])
        .filter(|&n| n > 0)
        .map(|n| n.min(6))
        .unwrap_or_else(|| {
            int(&gd.choices()["format"][if gd.is_solo() { "solo" } else { "multi" }]["cards"])
                .unwrap_or(if gd.is_solo() { 3 } else { 6 })
        })
        .max(0) as usize;
    let supply = |rng: &mut Rng, family| {
        let range = array(&sch["supplyTiers"]);
        let (lo, hi) = if family == "supply" && range.len() == 2 {
            (int(&range[0]).unwrap_or(1), int(&range[1]).unwrap_or(6))
        } else {
            (1, 6)
        };
        let mut items: Vec<_> = eligible_items(gd, lo, hi)
            .into_iter()
            .filter(|id| item_available(id))
            .collect();
        if items.is_empty() {
            items = eligible_items(gd, 1, 6)
                .into_iter()
                .filter(|id| item_available(id))
                .collect();
        }
        (0..n)
            .filter_map(|_| pick(rng, &items).map(|id| item_card(gd, id)))
            .collect::<Vec<_>>()
    };
    let mut cards = match family {
        "bounty" => bounty_draft_cards(gd, rng, n, &sch, round),
        "tactic" => tactic_draft_cards(gd, rng, n, stage, round, &bond_available),
        "shop" => shop_draft_cards(gd, rng, n, round, &item_available)
            .unwrap_or_else(|| supply(rng, family)),
        "supply" => supply(rng, family),
        _ => vec![],
    };
    if cards.is_empty() && family != "supply" {
        family = "supply";
        cards = supply(rng, family);
    }
    if cards.is_empty() {
        return None;
    }
    for (i, c) in cards.iter_mut().enumerate() {
        c["idx"] = json!(i);
        c["family"] = json!(family);
    }
    let info = &gd.choices()["families"][family];
    let name = info["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(match family {
            "bounty" => "悬赏决策",
            "supply" => "道具补给",
            "shop" => "机密商店",
            "tactic" => "战术决策",
            _ => family,
        });
    let event = pick(rng, array(&sch["events"][family]));
    Some(
        json!({"family":family,"name":name,"desc":info["desc"].as_str().unwrap_or_default(),"eventId":event,"cards":cards}),
    )
}

pub fn card_view(c: &Value) -> Value {
    let mut out = json!({"idx":c["idx"],"kind":c["kind"],"id":c["id"],"name":c["name"],"desc":c["desc"],"tier":c["tier"]});
    let extra: &[&str] = match c["kind"].as_str() {
        Some("bounty") => &["descRaw", "coin", "payout", "rounds", "enemyKey", "count"],
        Some("tactic") => &["team", "tacticKind"],
        Some("item") => {
            out["price"] = json!(0);
            &[]
        }
        _ => &[],
    };
    for &k in extra {
        out[k] = c[k].clone();
    }
    out
}

impl Match {
    pub fn roll_item_id(
        &mut self,
        pool: Option<&str>,
        tier: Option<i32>,
        max_tier: i32,
        shop_level: i32,
        exclude: &[String],
    ) -> Option<String> {
        let gd = &self.gd;
        let row = pool
            .map(|id| &gd.choices()["pools"][id])
            .unwrap_or(&Value::Null);
        let equip = row["kind"] == "equip";
        let owned = self.owned_stock();
        let owned: Vec<_> = owned.iter().collect();
        let from_items = |v: &Value| {
            v.as_str()
                .filter(|id| gd.item(id).is_some())
                .map(str::to_owned)
        };
        let mut weights = std::collections::BTreeMap::new();
        let mut list = if equip && !array(&row["weighted"]).is_empty() {
            array(&row["weighted"])
                .iter()
                .filter_map(|p| {
                    let id = p[0].as_str().filter(|id| {
                        gd.item(id).is_some() && self.item_pool.can_gain(id, &owned)
                    })?;
                    weights.insert(id, number(&p[1]));
                    Some(id.to_owned())
                })
                .collect::<Vec<_>>()
        } else if equip && !array(&row["items"]).is_empty() {
            array(&row["items"]).iter().filter_map(from_items).collect()
        } else {
            let ranges: Vec<_> = if equip && !array(&row["tiers"]).is_empty() {
                array(&row["tiers"])
                    .iter()
                    .filter_map(int)
                    .map(|t| (t, t))
                    .collect()
            } else if equip {
                vec![(
                    1,
                    if row["maxTier"] == "shopLevel" {
                        shop_level.clamp(1, 6)
                    } else {
                        6
                    },
                )]
            } else {
                vec![tier.map_or((1, max_tier.clamp(1, 6)), |t| (t, t))]
            };
            ranges
                .into_iter()
                .flat_map(|(lo, hi)| eligible_items(gd, lo, hi))
                .map(str::to_owned)
                .collect()
        };
        if equip {
            for id in array(&row["also"])
                .iter()
                .filter_map(Value::as_str)
                .filter(|id| gd.item(id).is_some())
            {
                if !list.iter().any(|s| s == id) {
                    list.push(id.into());
                    weights.insert(id, 1.);
                }
            }
        }
        let ids: Vec<_> = list
            .iter()
            .filter(|id| !exclude.contains(id))
            .map(String::as_str)
            .collect();
        let weights = (equip && !array(&row["weighted"]).is_empty()).then_some(&weights);
        self.item_pool
            .pick(&mut self.rng.meta, &ids, weights, &owned)
            .map(str::to_owned)
    }

    pub fn add_bounty(&mut self, seat: usize, card: &Value) -> bool {
        let Some(enemy) = card["enemyKey"]
            .as_str()
            .filter(|id| self.gd.enemy(id).is_some())
        else {
            return false;
        };
        let rounds = bounty_battles(card);
        let coin = number(&card["coin"]);
        let payout = if card["payout"] == "perfect" {
            "perfect"
        } else {
            "kill"
        };
        self.players[seat].bounties.push(json!({"id":format!("bounty:{}",self.state.next_uid()),"roundsLeft":rounds,
            "card":{"effectId":card.get("effectId").unwrap_or(&card["id"]),"name":card["name"].as_str().unwrap_or("悬赏"),
                "desc":card["desc"].as_str().unwrap_or_default(),"tier":card.get("tier").cloned().unwrap_or(json!(1)),
                "coin":coin.trunc().max(0.),"payout":payout,"rounds":rounds,"multiRound":is_multi_round_bounty(card),
                "enemyKey":enemy,"count":int(&card["count"]).unwrap_or(1).clamp(1,20)}}));
        true
    }

    pub fn offer_bounty_choice(
        &mut self,
        seat: usize,
        cards: &[Value],
        source: &str,
    ) -> MoveResult {
        self.gate(seat)?;
        if cards.is_empty() || !self.players[seat].personal_choice.is_null() {
            return Err(BAD_TARGET);
        }
        let mut cards = cards.to_vec();
        shuffle(&mut self.rng.meta, &mut cards);
        cards.truncate(3);
        let uid = self.state.next_uid();
        self.players[seat].personal_choice = json!({"id":format!("{}.choice.{}",self.state.battle_prefix,uid),"round":self.state.round,"sourceItemId":source,"cards":cards});
        Ok(())
    }

    pub fn pick_personal_choice(&mut self, seat: usize, idx: usize, id: &str) -> MoveResult {
        self.apply_pick_personal_choice(seat, idx, id)
    }

    fn apply_pick_personal_choice(&mut self, seat: usize, idx: usize, id: &str) -> MoveResult {
        self.gate(seat)?;
        let pending = &self.players[seat].personal_choice;
        if pending["id"] != id || pending["round"] != self.state.round {
            return Err(BAD_TARGET);
        }
        let card = array(&pending["cards"])
            .get(idx)
            .cloned()
            .ok_or(BAD_TARGET)?;
        if !self.add_bounty(seat, &card) {
            return Err(BAD_TARGET);
        }
        self.players[seat].personal_choice = Value::Null;
        Ok(())
    }

    pub fn sp_card_available(&self, card: &Value) -> bool {
        if card.is_null() {
            return false;
        }
        let taken = card["idx"]
            .as_u64()
            .is_some_and(|i| !self.state.sp["taken"][i.to_string()].is_null());
        !taken
            && (card["kind"] != "item"
                || card["id"].as_str().is_some_and(|id| self.can_gain_item(id)))
    }

    pub fn pick_sp_card(&mut self, seat: usize, idx: usize) -> MoveResult {
        if self.state.phase != Phase::SpDraft || self.state.sp.is_null() {
            return Err(MoveError("WRONG_PHASE", None));
        }
        let ps = self.players.get(seat).ok_or(BAD_TARGET)?;
        if !ps.alive {
            return Err(MoveError("ELIMINATED", None));
        }
        let player = ps.player_id.clone();
        if !self.state.sp["picks"][&player].is_null() {
            return Err(MoveError("ALREADY", None));
        }
        let turn = self.state.sp["idx"].as_u64().unwrap_or(0) as usize;
        if self.state.sp["order"][turn] != player {
            return Err(MoveError("NOT_YOUR_TURN", None));
        }
        let card = array(&self.state.sp["cards"])
            .get(idx)
            .cloned()
            .ok_or(BAD_TARGET)?;
        if !self.sp_card_available(&card) {
            return Err(SOLD_OUT);
        }
        self.state.sp["picks"][&player] = json!(idx);
        self.state.sp["taken"][idx.to_string()] = json!(player);
        self.apply_card(seat, &card);
        self.start_sp_turn();
        Ok(())
    }

    pub(crate) fn start_sp_turn(&mut self) {
        let order = array(&self.state.sp["order"]);
        let start = self.state.sp["idx"].as_u64().unwrap_or(0) as usize;
        let next = (start..order.len())
            .find(|&i| {
                self.players.iter().any(|p| {
                    p.alive
                        && order[i] == p.player_id
                        && self.state.sp["picks"][&p.player_id].is_null()
                })
            })
            .unwrap_or(order.len());
        let exhausted = next == order.len();
        self.state.sp["idx"] = json!(next);
        if exhausted
            || !array(&self.state.sp["cards"])
                .iter()
                .any(|c| self.sp_card_available(c))
        {
            self.set_deadline(None, false);
            self.later(0., MatchEvent::FinishSpDraft);
            return;
        }
        if truthy(&self.state.sp["untimed"]) {
            self.set_deadline(None, false);
        } else {
            let seconds = if self.state.is_solo
                && truthy(&self.gd.config()["version"]["rules"]["soloTimed"])
            {
                150.
            } else {
                self.gd.timer(if next == 0 { "spFirst" } else { "spTurn" })
            };
            self.set_deadline(Some(seconds), false);
            self.state.sp["turnDeadline"] = json!(self.state.deadline);
        }
    }

    pub fn apply_card(&mut self, seat: usize, card: &Value) {
        let picker = self.players[seat].player_id.clone();
        let mut targets = vec![seat];
        if card["kind"] == "tactic" && truthy(&card["team"]) {
            targets.extend(
                self.players
                    .iter()
                    .enumerate()
                    .filter(|(i, p)| *i != seat && p.alive)
                    .map(|(i, _)| i),
            );
        }
        let key = format!("choice:{}", card["id"].as_str().unwrap_or_default());
        for target in targets {
            let mut ev = json!({"card":card,"family":card["family"],"picker":picker,"forTeammate":target!=seat});
            if !self.run_choice(target, card, &mut ev) {
                self.apply_default_card(target, card);
            }
            self.dispatch_effect(target, "onChoicePick", None, None, ev, Some(&key));
            self.recompute_player(target);
        }
    }

    fn apply_default_card(&mut self, seat: usize, card: &Value) {
        let Some(id) = card["id"].as_str() else {
            return;
        };
        match card["kind"].as_str() {
            Some("bounty") => {
                let src = array(&self.gd.choices()["cards"]["bounty"])
                    .iter()
                    .find(|c| c["effectId"] == id)
                    .unwrap_or(card)
                    .clone();
                self.add_bounty(seat, &src);
                return;
            }
            Some("item") => {
                self.acquire_item(
                    seat,
                    id,
                    ItemGain {
                        source: "choice",
                        ..Default::default()
                    },
                );
                return;
            }
            Some("tactic") => {}
            _ => return,
        }
        let gd = self.gd.clone();
        let eff = gd.effect(id).unwrap_or(&Value::Null);
        let mut handled = false;
        let mut battle = false;
        for b in array(&eff["buffs"]) {
            let bb = &b["bb"];
            let bs = &b["bbStr"];
            let count = int(&bb["count"]).unwrap_or(1);
            match b["key"].as_str() {
                Some("global_special_choice_gain_equip") => {
                    for _ in 0..count.min(32) {
                        if let Some(id) = self.roll_item_id(bs["pool"].as_str(), None, 6, 6, &[]) {
                            self.acquire_item(
                                seat,
                                &id,
                                ItemGain {
                                    source: "choice",
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
                Some("global_special_choice_bond_addlayer") => {
                    for id in bond_list(&bs["bond_list"]) {
                        self.add_layers(seat, id, f64::from(count), false, "choice");
                    }
                }
                Some("global_special_choice_gain_coin") => {
                    self.players[seat].add_funds(f64::from(count));
                }
                Some("global_special_choice_refresh_free") => {
                    self.players[seat].shop.free_refreshes += count
                }
                Some("single_special_choice_gloden_equip_chess") => self.add_choice_ref(
                    seat,
                    card,
                    eff,
                    "effect:builtin_next_buy_golden_item",
                    Some(count),
                    false,
                ),
                Some("single_special_choice_gloden_char_chess") => self.add_choice_ref(
                    seat,
                    card,
                    eff,
                    "effect:builtin_next_buy_elite",
                    Some(count),
                    false,
                ),
                Some("single_special_choice_gain_bond_chess") => {
                    let level = self.players[seat].shop.level.max(1);
                    for _ in 0..count.min(32) {
                        if let Some(id) = self
                            .roll_meta_chess(seat, level, None, bs["bond"].as_str(), None)
                            .or_else(|| {
                                self.roll_meta_chess(seat, 6, None, bs["bond"].as_str(), None)
                            })
                        {
                            self.acquire_chess(seat, &id, true, false, "choice", false);
                        }
                    }
                }
                Some("auto_chess_change_map") => {
                    for (alias, v) in entries(bb).filter(|(k, _)| k.contains('#')) {
                        self.players[seat].device_overrides[alias] = json!(number(v) != 0.);
                    }
                    self.players[seat].invalidate_deploy_map();
                    battle = true;
                    continue;
                }
                Some("global_special_choice_all_activated") => continue,
                _ => {
                    battle = true;
                    continue;
                }
            }
            handled = true;
        }
        if battle || !handled {
            self.add_choice_ref(seat, card, eff, &format!("choice:{id}"), None, true);
        }
    }

    fn add_choice_ref(
        &mut self,
        seat: usize,
        card: &Value,
        eff: &Value,
        key: &str,
        counter: Option<i32>,
        battle: bool,
    ) {
        let id = card["id"].as_str().unwrap_or_default();
        let uid = self.state.next_uid();
        self.players[seat].effects.push(json!({"id":format!("{id}#{uid}"),"key":key,"name":card["name"],"desc":card["desc"],
            "iconKind":if truthy(&card["team"]){"team"}else{"choice"},"iconId":eff["decoIconId"].as_str().filter(|s| !s.is_empty()).unwrap_or(id),
            "counter":counter,"battle":battle,"params":eff.get("params").cloned().unwrap_or(json!({})),"data":{"effectId":id,"tacticKind":card["tacticKind"]}}));
    }
}

impl Match {
    pub(crate) fn roll_meta_pool(
        &mut self,
        seat: usize,
        pool_id: &str,
    ) -> Option<(PieceKind, String)> {
        let gd = self.gd.clone();
        let row = &gd.choices()["pools"][pool_id];
        let level = self.players[seat].shop.level.clamp(1, 6);
        if row["kind"] == "equip" {
            return self
                .roll_item_id(Some(pool_id), None, 6, level, &[])
                .map(|id| (PieceKind::Item, id));
        }
        if !row.is_object() {
            return None;
        }
        let free = |id: &str| {
            self.gd.chess(id).is_some_and(|r| !self.chess_excluded(r))
                && (!self.pool.has(&gd.base_id_of(id)) || self.pool.left(&gd.base_id_of(id)) > 0)
        };
        let list = array(&row["items"]);
        let weights = array(&row["weighted"]);
        let id = if !weights.is_empty() {
            let pairs: Vec<_> = weights
                .iter()
                .filter_map(|r| Some((r[0].as_str().filter(|id| free(id))?, number(&r[1]))))
                .collect();
            weighted_pick(&mut self.rng.meta, &pairs).map(|id| (*id).to_owned())
        } else if !list.is_empty() {
            let list: Vec<_> = list
                .iter()
                .filter_map(Value::as_str)
                .filter(|id| free(id))
                .collect();
            pick(&mut self.rng.meta, &list).map(|id| (*id).to_owned())
        } else {
            let max = if row["maxTier"] == "shopLevel" {
                level
            } else {
                int(&row["maxTier"]).unwrap_or(6)
            };
            let min = int(&row["minTier"]).unwrap_or(1);
            self.roll_meta_chess(
                seat,
                max,
                int(&row["tier"]),
                row["bond"].as_str(),
                Some(&|id| gd.tier_of(id) >= min),
            )
        }?;
        Some((
            PieceKind::Chess,
            if truthy(&row["golden"]) {
                gd.golden_id_of(&id).map(|s| s.into_owned()).unwrap_or(id)
            } else {
                id
            },
        ))
    }
}

const BOUNTY_KEYS: [&str; 3] = [
    "add_enemy_kill_gain_coin",
    "add_enemy_selfbattle_win_gain_coin",
    "next_battle_add_enemy_win_gain_coin",
];

fn bounty_of(effect: &Value, card: &Value) -> Option<Value> {
    let (key, buff) = BOUNTY_KEYS.into_iter().find_map(|key| {
        array(&effect["buffs"])
            .iter()
            .find(|b| b["key"] == key && b["bbStr"]["enemy_id"].is_string())
            .map(|b| (key, b))
    })?;
    let bb = &buff["bb"];
    let coin = numeric_or(&bb["coin"], numeric_or(&effect["enemyPrice"], 0.))
        .trunc()
        .max(0.) as i32;
    let rounds = if key == "next_battle_add_enemy_win_gain_coin" {
        1
    } else {
        (numeric_or(&bb["round"], 1.).trunc() as i32).clamp(1, 99)
    };
    Some(
        json!({"effectId":effect["effectId"],"name":effect["name"].as_str().or(card["name"].as_str()).unwrap_or("悬赏"),
        "desc":effect["desc"].as_str().or(card["desc"].as_str()).unwrap_or_default(),
        "tier":int(&card["tier"]).unwrap_or(coin.clamp(1,3)),"coin":coin,"payout":if key == BOUNTY_KEYS[0] {"kill"} else {"perfect"},
        "rounds":rounds,"multiRound":rounds>1,"enemyKey":buff["bbStr"]["enemy_id"],"count":numeric_or(&bb["count"],1.).trunc().max(1.)}),
    )
}

fn numeric_or(value: &Value, fallback: f64) -> f64 {
    if value.is_null() || value.as_str().is_some_and(|s| s.trim().is_empty()) {
        return fallback;
    }
    let n = number(value);
    if n.is_finite() { n } else { fallback }
}

fn bench_gate(effect: &Value, n: usize) -> Option<bool> {
    for b in array(&effect["buffs"]) {
        let p = Value::Object(crate::band_commands::params_of(b));
        let count = numeric_or(&p["count"], 0.).trunc().max(0.) as usize;
        match b["key"].as_str() {
            Some("global_special_choice_prep_finish_bench_at_least") => return Some(n >= count),
            Some("global_special_choice_prep_finish_bench_at_most") => return Some(n <= count),
            Some("global_special_choice_prep_finish_same_row_at_least") => return None,
            _ => {}
        }
    }
    None
}

impl Match {
    fn run_choice(&mut self, seat: usize, card: &Value, ev: &mut Value) -> bool {
        let Some(id) = card["id"].as_str() else {
            return false;
        };
        if self.run_effect_key(
            seat,
            &format!("choice:{id}"),
            "onChoicePick",
            crate::effects_meta::EffectSource::Choice(card),
            ev,
        ) {
            return true;
        }
        let gd = self.gd.clone();
        let effect = gd.effect(id).unwrap_or(&Value::Null);
        let cards = &gd.choices()["cards"];
        let bounty = array(&cards["bounty"]).iter().find(|c| c["effectId"] == id);
        let tactic = array(&cards["tactic"]).iter().find(|c| c["effectId"] == id);
        if effect["effectType"] == "ENEMY_GAIN" || bounty.is_some() {
            if !truthy(&ev["forTeammate"]) {
                if let Some(bounty) =
                    bounty_of(effect, bounty.unwrap_or(&Value::Null)).or_else(|| bounty.cloned())
                {
                    self.add_bounty(seat, &bounty);
                }
            }
        } else if effect["effectType"] == "BUFF_GAIN" || tactic.is_some() {
            self.apply_tactic(seat, card, effect, tactic);
        } else if card["kind"] == "item" && gd.item(id).is_some() {
            if !truthy(&ev["forTeammate"]) {
                self.acquire_item(
                    seat,
                    id,
                    ItemGain {
                        source: "choice",
                        ..Default::default()
                    },
                );
            }
        } else {
            return false;
        }
        true
    }

    fn apply_tactic(
        &mut self,
        seat: usize,
        card: &Value,
        effect: &Value,
        catalogue: Option<&Value>,
    ) {
        if !effect["buffs"].is_array() {
            return;
        }
        let id = card["id"].as_str().unwrap_or_default();
        let team = catalogue.map_or_else(|| truthy(&card["team"]), |r| truthy(&r["team"]));
        let name = effect["name"]
            .as_str()
            .or(card["name"].as_str())
            .unwrap_or(id);
        let desc = effect["desc"]
            .as_str()
            .or(card["desc"].as_str())
            .unwrap_or_default();
        let icon = effect["decoIconId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let data = json!({"effectId":id,"tacticKind":catalogue.map_or(&card["tacticKind"],|r| &r["kind"]),"team":team,"round":self.state.round});
        let add_ref = |m: &mut Match,
                       key: &str,
                       battle: bool,
                       count: Option<i32>,
                       params: Value| {
            let effects = &mut m.players[seat];
            let counter = effects
                .counters
                .get("choices:refSeq")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                + 1;
            effects
                .counters
                .insert("choices:refSeq".into(), json!(counter));
            let mut r = json!({"id":format!("choice:{id}#{counter}"),"key":key,"name":name,"desc":desc,"iconKind":if team {"team"} else {"choice"},
                "iconId":icon,"battle":battle,"params":params,"data":data});
            if let Some(n) = count {
                r["counter"] = json!(n);
            }
            effects.effects.push(r);
        };
        let mut battle = false;
        let mut aliases = serde_json::Map::new();
        for b in array(&effect["buffs"]) {
            let p = Value::Object(crate::band_commands::params_of(b));
            let count = numeric_or(&p["count"], 1.).trunc().max(0.) as i32;
            match b["key"].as_str() {
                Some("global_special_choice_gain_equip") => {
                    for _ in 0..count.min(32) {
                        let id = p["pool"]
                            .as_str()
                            .and_then(|p| self.roll_meta_pool(seat, p))
                            .filter(|(k, _)| *k == PieceKind::Item)
                            .map(|(_, id)| id)
                            .or_else(|| self.roll_item_id(None, Some(1), 6, 6, &[]));
                        if let Some(id) = id {
                            self.acquire_item(
                                seat,
                                &id,
                                ItemGain {
                                    source: "choice",
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
                Some("global_special_choice_bond_addlayer") => {
                    for bond in bond_list(&p["bond_list"]) {
                        self.add_layers(seat, bond, f64::from(count), false, "choice");
                    }
                }
                Some("global_special_choice_gain_coin") => {
                    self.players[seat].add_funds(f64::from(count));
                }
                Some("global_special_choice_refresh_free") => {
                    self.players[seat].shop.free_refreshes += count
                }
                Some(
                    key @ ("single_special_choice_gloden_equip_chess"
                    | "single_special_choice_gloden_char_chess"),
                ) => {
                    if count > 0 {
                        let key = if key == "single_special_choice_gloden_char_chess" {
                            "effect:builtin_next_buy_elite"
                        } else {
                            "effect:builtin_next_buy_golden_item"
                        };
                        add_ref(self, key, false, Some(count), json!({"count":count}));
                    }
                }
                Some("single_special_choice_gain_bond_chess") => {
                    if let Some(bond) = p["bond"].as_str() {
                        let level = self.players[seat].shop.level.max(1);
                        for _ in 0..count.min(32) {
                            if let Some(id) = self
                                .roll_meta_chess(seat, level, None, Some(bond), None)
                                .or_else(|| self.roll_meta_chess(seat, 6, None, Some(bond), None))
                            {
                                self.grant_chess(seat, &id, "choice", false, true);
                            }
                        }
                    }
                }
                Some("auto_chess_change_map") => {
                    for (k, v) in entries(&p).filter(|(k, _)| k.contains('#')) {
                        aliases.insert(k.clone(), json!(i32::from(numeric_or(v, 0.) != 0.)));
                    }
                    battle = true;
                }
                Some(
                    "global_special_choice_all_activated"
                    | "global_special_choice_prep_finish_bench_at_least"
                    | "global_special_choice_prep_finish_bench_at_most"
                    | "global_special_choice_prep_finish_same_row_at_least",
                ) => {}
                Some(key) if !key.is_empty() => battle = true,
                _ => {}
            }
        }
        let ps = &mut self.players[seat];
        for (alias, v) in &aliases {
            ps.device_overrides[alias] = json!(v != 0);
            ps.invalidate_deploy_map();
        }
        if battle || !aliases.is_empty() {
            if let Some(ok) = bench_gate(effect, ps.hand.iter().chain(&ps.temp).flatten().count()) {
                aliases.insert("prepOk".into(), json!(ok));
            }
            add_ref(
                self,
                &format!("choice:{id}"),
                true,
                None,
                Value::Object(aliases),
            );
        }
    }

    pub(crate) fn update_tactic_gate(&mut self, seat: usize, reference: &Value) -> bool {
        let id = reference["data"]["effectId"]
            .as_str()
            .or_else(|| reference["key"].as_str()?.strip_prefix("choice:"))
            .unwrap_or_default();
        let Some(effect) = self.gd.effect(id) else {
            return false;
        };
        let ps = &mut self.players[seat];
        let n = ps.hand.iter().chain(&ps.temp).flatten().count();
        let Some(ok) = bench_gate(effect, n) else {
            return false;
        };
        if let Some(r) = ps.effects.iter_mut().find(|r| r["id"] == reference["id"]) {
            r["params"]["prepOk"] = json!(ok);
            r["params"]["bench"] = json!(n);
        }
        true
    }
}
