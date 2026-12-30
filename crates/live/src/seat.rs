//! Translate the acting seat's visible facts to the match's own data types.
use crate::{field, pieces};
use serde_json::{Value, json};
use simcore_match::{
    band_commands::command_skill, board, bonds_meta::compute_bonds, match_state::Match,
    player_state::PlayerState,
};

/// A card without a reading of its own is as frozen as it last was, or else as the whole shop is.
pub fn spell_out_freeze(shop: &mut Value, known: Option<&PlayerState>) {
    let Some(frozen) = shop["frozen"].as_bool() else {
        return;
    };
    let known = known.filter(|ps| ps.shop.frozen == frozen);
    for (i, slot) in shop["slots"].as_array_mut().into_iter().flatten().enumerate() {
        if slot.is_object() && slot["frozen"].is_null() {
            let old = known.and_then(|ps| ps.shop.slots.get(i));
            let old = old.filter(|old| old["id"] == slot["id"] && old["sold"] != true);
            slot["frozen"] = old.map_or(json!(frozen), |old| old["frozen"].clone());
        }
    }
}

/// The page of a leader's rest shows the life of the whole team where other rounds show the seat's own.
pub fn name_team_life(view: &mut Value) {
    let life = view.pointer_mut("/self/lp").map(Value::take).unwrap_or_default();
    if !life.is_null() {
        view["teamLp"] = life;
    }
}

pub fn read(
    game: &mut Match,
    seat: usize,
    me: &Value,
    prior: Option<&PlayerState>,
    life: f64,
) -> Result<(), String> {
    let ps = &mut game.players[seat];
    let gd = &game.gd;
    let round = game.state.round;
    let boss = round == gd.boss_round() || gd.hidden_round() == Some(round);
    let side = match me.get("deployField") {
        None if !boss => "normal",
        Some(Value::String(s)) if boss == (s != "normal") => s,
        _ => return Err("observed deployField required for this round".into()),
    };
    ps.set_observed_field(side)?;
    if boss {
        game.state.team_lp = Some(life);
    } else {
        ps.lp = life;
    }
    ps.funds = amount(me, "funds")?;
    if life == 0. || me["alive"] == false || me["ready"] == true {
        return Err("seat not taking prep actions".into());
    }
    ps.band_id = field(me, "strategy")?;
    if ps.band_id.as_ref().is_some_and(|id| !gd.band_allowed(id)) {
        return Err("unavailable strategy".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for bond in if me["bonds"].is_null() {
        &[][..]
    } else {
        crate::rows(me, "bonds")?
    } {
        let id = field::<String>(bond, "bondId")?;
        if gd.bond(&id).is_none() || !seen.insert(id.clone()) {
            return Err("unknown or duplicate bond".into());
        }
        if gd.no_stack(&id) {
            ps.layers.insert(id, 0.);
        } else if !bond["layers"].is_null() {
            ps.layers.insert(id, amount(bond, "layers")?);
        }
    }
    let command = &me["command"];
    if let Some(id) = command["effectId"].as_str() {
        if ps.command["currentEffectId"] != id {
            ps.command =
                json!({"bandId":ps.band_id,"currentEffectId":id,"records":{id:{"round":round}}});
        }
        let skill = command_skill(gd, ps).ok_or("unknown command")?;
        if ps.command["records"][id]["currentCost"].is_null() {
            ps.command["records"][id]["currentCost"] = skill["cost"].clone();
        }
    }
    let shop = &me["shop"];
    let level = field::<i32>(shop, "level")?;
    if !(1..=gd.max_shop_level()).contains(&level) {
        return Err("invalid shop level".into());
    }
    ps.shop.level = level;
    let free = field::<Option<i32>>(shop, "freeRefreshes")?;
    let refresh = field::<Option<f64>>(shop, "refreshPrice")?;
    if free.is_some_and(|n| n < 0)
        || refresh.is_some_and(|price| price < 0.)
        || matches!((free,refresh),(Some(n),Some(price)) if (n>0)!=(price==0.))
    {
        return Err("inconsistent refresh price".into());
    }
    if let Some(n) = free {
        ps.shop.free_refreshes = n;
    } else if let Some(price) = refresh {
        ps.shop.free_refreshes = i32::from(price == 0.);
    }
    if let Some(frozen) = field::<Option<bool>>(shop, "frozen")? {
        ps.shop.frozen = frozen;
    }
    if !shop["upgradePrice"].is_null() {
        ps.shop.upgrade_price = json!(amount(shop, "upgradePrice")?);
    }
    if me.get("canArrange").is_some_and(|v| !v.is_boolean()) {
        return Err("invalid canArrange".into());
    }
    field::<Option<bool>>(me, "overflowWarning")?;
    if !me["deployMap"].is_null() {
        terrain(game, seat, crate::rows(me, "deployMap")?)?;
    }
    let mut offer = shop["offer"].clone();
    if !offer.is_null() {
        slots(game, seat, &offer)?;
        let offers = &mut game.players[seat].offers;
        if let Some(first) = offers.first_mut() {
            for (k, v) in offer.as_object().ok_or("invalid offer")? {
                if !v.is_null() {
                    first[k] = v.clone();
                }
            }
        } else {
            game.enqueue_offer(seat, offer.take());
        }
    } else if shop.get("offer").is_some() {
        game.players[seat].offers.clear();
    }
    let mut visible = slots(game, seat, shop)?;
    let mut pricing = game.clone();
    for slot in visible.iter_mut().filter(|s| !s.is_null()) {
        let price = slot.as_object_mut().unwrap().remove("pinnedPrice").unwrap();
        if price.as_f64() != Some(pricing.price_of(seat, slot)) {
            slot["pinnedPrice"] = price;
        }
    }
    // An empty tile can be a sold card. Keep its identity from the
    // confirmed purchase until the match replaces it on a shop roll.
    let known = &game.players[seat].shop.slots;
    if visible.len() == known.len() {
        for (slot, old) in visible.iter_mut().zip(known) {
            if slot.is_null() && old["sold"] == true {
                slot.clone_from(old);
            }
        }
    }
    if !visible.is_empty() || shop["offer"].is_null() || prior.is_none() {
        game.players[seat].shop.slots = visible;
    }
    // The level tells which slots are for equipment.
    let layout = game.gd.shop_slots(level);
    let shop = &mut game.players[seat].shop;
    let size = ["chess", "item"].iter().filter_map(|k| layout[k].as_u64()).sum::<u64>();
    if !shop.extra.contains_key("layout") && shop.slots.len() as u64 == size {
        shop.extra.insert("layout".into(), layout);
    }
    pieces::read(game, seat, me, prior)?;
    if game.players[seat].command.is_null() && command.is_object() {
        game.sync_command(seat);
    }
    if !command["usesLeft"].is_null() {
        game.restore_command_counter(seat, amount(command, "usesLeft")?)?;
    }
    let ps = &mut game.players[seat];
    if let Some(id) = ps.command["currentEffectId"].as_str().map(str::to_owned) {
        let row = &mut ps.command["records"][&id];
        if !command["cooldown"].is_null() {
            row["readyRound"] = json!(f64::from(round) + amount(command, "cooldown")?);
        }
        if !command["currentCost"].is_null() {
            amount(command, "currentCost")?;
            row["currentCost"] = command["currentCost"].clone();
        }
    }
    // Read positions without applying deployment or reward effects.
    ps.bonds = compute_bonds(&game.gd, ps);
    Ok(())
}

// The optional map lists all currently usable tiles, including changes from
// destroyed obstacles or newly placed platforms. Keep the season's ordering.
fn terrain(game: &mut Match, seat: usize, tiles: &[Value]) -> Result<(), String> {
    let ps = &game.players[seat];
    let mut remaining = game
        .deploy_map_for(ps, None)
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut overrides = ps.tile_overrides.as_object().cloned().unwrap_or_default();
    let mut seen = std::collections::BTreeSet::new();
    for tile in tiles {
        let loc = (field(tile, "row")?, field(tile, "col")?);
        let kind: &str = field(tile, "position")?;
        if !board::in_field(loc) || !seen.insert(loc) || !matches!(kind, "melee" | "ranged") {
            return Err("invalid or duplicate deployMap tile".into());
        }
        if remaining.remove(&loc).is_none_or(|p| p.as_str() != kind) {
            overrides.insert(board::tile_key(loc), json!(kind));
        }
    }
    // The panel leaves out the tiles that a chest takes, which are free again once it is gone.
    let round = game.state.round;
    remaining.retain(|&loc, _| !ps.deployment_blocked(round, loc));
    for loc in remaining.keys() {
        overrides.insert(board::tile_key(*loc), json!("none"));
    }
    game.players[seat].tile_overrides = Value::Object(overrides);
    let ps = &game.players[seat];
    let map = game.deploy_map_for(ps, None);
    let usable = map.iter().filter(|(loc, _)| seen.contains(loc) || !ps.deployment_blocked(round, *loc));
    if usable.count() != tiles.len() {
        return Err("unusable tile in deployMap".into());
    }
    Ok(())
}

pub fn amount(obj: &Value, key: &str) -> Result<f64, String> {
    obj[key]
        .as_f64()
        .filter(|v| *v >= 0.)
        .ok_or_else(|| format!("missing or invalid {key}"))
}

fn slots(game: &Match, seat: usize, page: &Value) -> Result<Vec<Value>, String> {
    crate::rows(page, "slots")?
        .iter()
        .map(|s| {
            if s.is_null() {
                return Ok(Value::Null);
            }
            let id: &str = field(s, "id")?;
            let kind: &str = field(s, "kind")?;
            let gd = &game.gd;
            let base = match kind {
                "chess" if game.players[seat].chess(gd, id).is_some() => gd.chess_price(id),
                "item" if gd.item(id).is_some() => gd.item_price(id),
                _ => return Err(format!("unknown {kind} in shop or reward")),
            };
            if let Some(name) = field::<Option<&str>>(s, "standIn")?
                && (kind != "chess" || name.trim().is_empty())
            {
                return Err("invalid standIn".into());
            }
            let price = amount(s, "price")?;
            let sold = field::<Option<bool>>(s, "sold")?.unwrap_or(false);
            let frozen = field::<Option<bool>>(s, "frozen")?.unwrap_or(false);
            Ok(json!({"kind":kind,"id":id,"basePrice":base,"price":price,
            "pinnedPrice":price,"sold":sold,"frozen":frozen}))
        })
        .collect()
}

fn stand_ins(shown: &Value, observed: &mut Value) {
    let cards = shown["slots"].as_array().into_iter().flatten();
    let slots = observed.get_mut("slots").and_then(Value::as_array_mut).into_iter().flatten();
    for (card, slot) in cards.zip(slots) {
        if let (Some(name), Some(slot)) = (card["standIn"].as_str(), slot.as_object_mut()) {
            slot.insert("standIn".into(), json!(name));
        }
    }
}

pub fn visible_actions(frame: &mut Value, me: &Value, complete: bool) {
    let shown = &me["shop"];
    let observed = &mut frame["observation"]["self"];
    if !complete {
        for key in ["pendingFunds", "itemIncome", "roundGained", "perfectStreak"] {
            observed[key] = Value::Null;
        }
        observed["overflowWarning"] = me["overflowWarning"].clone();
    }
    // The lineup reveals bond counts, but a missing layer reading is not zero.
    if !complete && let Some(bonds) = observed["bonds"].as_array_mut() {
        for bond in bonds {
            if bond["noStack"] != true
                && !me["bonds"]
                    .as_array()
                    .is_some_and(|rows| rows.iter().any(|b| b["bondId"] == bond["bondId"]))
            {
                bond["layers"] = Value::Null;
            }
        }
    }
    if me["canArrange"] == false {
        observed["canArrange"] = Value::Bool(false);
        observed["moves"] = json!([]);
    }
    let shop = &mut observed["shop"];
    // A replacement has the same shop slot and ID, but a different visible name.
    stand_ins(shown, shop);
    if !shown["offer"].is_null() {
        stand_ins(&shown["offer"], &mut shop["offer"]);
    }
    for key in ["freeRefreshes", "frozen", "upgradePrice"] {
        if shown[key].is_null() {
            shop[key] = Value::Null;
        }
    }
    let free = shown["freeRefreshes"].as_i64().is_some_and(|n| n > 0);
    if !free {
        shop["refreshPrice"] = shown["refreshPrice"].clone();
    }
    let refresh = shop["refreshPrice"].as_f64();
    let command = &me["command"];
    let funds = me["funds"].as_f64();
    let was_usable = frame["observation"]["self"]["command"]["usable"] == true;
    let has_command = !frame["observation"]["self"]["command"].is_null();
    if let Some(actions) = frame["legal"].as_array_mut() {
        actions.retain(|a| match a[0].as_str() {
            Some("freeze") => shown["frozen"].is_boolean(),
            Some("levelUp") => shown["upgradePrice"].is_number(),
            Some("refresh") => refresh
                .zip(funds)
                .is_some_and(|(cost, funds)| (cost > 0. || free) && cost <= funds),
            Some("useCommand") => command["lit"] != false,
            _ => true,
        });
        if has_command && (!complete || (command["lit"] == false && was_usable)) {
            let targets = actions
                .iter()
                .filter(|a| a[0] == "useCommand")
                .map(|a| a[2].clone())
                .collect::<Vec<_>>();
            let cmd = &mut frame["observation"]["self"]["command"];
            cmd["usable"] = json!(!targets.is_empty());
            cmd["targets"] = json!(targets);
        }
    }
}
