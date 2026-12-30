//! Economy and choice actions for the acting seat. Keep prices, shop slot
//! indices and item identities identical in the observation and action list.

use super::rows::Slot;
use crate::{
    array,
    band_commands::command_skill,
    match_state::Match,
    number,
    player_state::{Piece, PieceKind},
    truthy,
};
use serde_json::{Map, Value, json};

pub(super) struct Menu<'a> {
    pub shop: Value,
    pub slots: Vec<Option<Slot<'a>>>,
    source: &'a [Value],
    pub command: Value,
    pub board: Vec<(&'a str, &'a Piece)>,
    pub can_arrange: bool,
}

/// Visible effect to look for after a use. This is a property of the item,
/// never a prediction that an effect succeeded (e.g. a non-stacking bond).
pub(super) fn equip_effect(record: &Value) -> &'static str {
    if !record["kind"]
        .as_str()
        .is_some_and(|k| k.starts_with("consume_on_equip"))
    {
        return "wear";
    }
    match record["buffs"][0]["key"].as_str().unwrap_or_default() {
        "equip_destory_gain_random_coin" | "equip_destory_gain_coin" => "funds",
        "use_equip_bond_layer" => "layers",
        "use_equip_next_gold" => "pendingFunds",
        "gain_coin_when_round_start" => "itemIncome",
        "equip_use_deploy" => "deployCap",
        "use_equip_take_shop" | "equip_destory_first_bond_char" | "use_equip_reward_same_tier" => {
            "recruit"
        }
        "use_equip_spe_goods_equip" | "use_equip_spe_goods_first_bond" => "offer",
        "equip_tier_recr_gift" => "sacrifice",
        "equip_destory_skill_pool" => "command",
        "equip_use_main_bond" => "refresh",
        "equip_round_start_upgrade_char" => "wear",
        "use_equip_upgrade_char" => "promote",
        _ => "unknown",
    }
}

fn card<'a>(game: &'a Match, seat: usize, slot: &'a Value, price: f64) -> Option<Slot<'a>> {
    let id = slot["id"].as_str()?;
    let ps = &game.players[seat];
    let item = slot["kind"] == "item";
    let record = if item {
        game.gd.item(id)
    } else {
        ps.chess(&game.gd, id)
    }
    .unwrap_or(&Value::Null);
    let bonds = if !item {
        array(&record["bonds"])
    } else if record["giveBondId"]
        .as_str()
        .is_some_and(|id| game.gd.bond(id).is_some())
    {
        std::slice::from_ref(&record["giveBondId"])
    } else {
        &[]
    };
    Some(Slot {
        id,
        kind: &slot["kind"],
        price,
        sold: truthy(&slot["sold"]),
        frozen: truthy(&slot["frozen"]),
        tier: &record["tier"],
        bonds,
        on_equip: item.then(|| equip_effect(record)),
        diy: if item {
            None
        } else {
            ps.diy_pick_of(id).map(|pick| json!(pick))
        },
    })
}

// Pricing hooks and command feasibility can mutate counters or consume random
// numbers. Use one scratch copy for the entire menu, never the running match.
// `closed`: a full-screen page covers the shop. Its level and a waiting reward are still known.
pub(super) fn menu(game: &Match, seat: usize, closed: bool) -> Menu<'_> {
    let ps = &game.players[seat];
    let shop = &ps.shop;
    let mut scratch: Option<Match> = None;
    // A reward replaces the normal cards. Do not expose the shop behind it
    // or run any of its price hooks. Everything but the goods stays open.
    let covered = closed || !ps.offers.is_empty();
    let offer = ps.offers.first();
    let source = match offer {
        _ if closed => &[],
        Some(o) => array(&o["slots"]),
        None => shop.slots.as_slice(),
    };
    let slots = source
        .iter()
        .map(|s| {
            if s.is_null() {
                return None;
            }
            let price = if covered {
                s["price"].as_f64().unwrap_or(0.).trunc().max(0.)
            } else if let Some(trial) = &mut scratch {
                trial.price_of(seat, s)
            } else if let Some(price) = game.simple_price(seat, s) {
                price
            } else {
                scratch.insert(game.clone()).price_of(seat, s)
            };
            card(game, seat, s, price)
        })
        .collect();
    let offer = ps.offers.first().map(|offer| {
        let mut view = json!({"source":offer["source"]});
        view["slots"] = Value::Array(Vec::new());
        view["picks"] = offer["picks"].clone();
        view["taken"] = offer["taken"].clone();
        view
    });
    let can_arrange = game.can_arrange(seat);
    let mut command = game.command_view(seat);
    // A draft or reward page obscures the rolled shop. Its hidden
    // equipment slots cannot be public command targets.
    if command["targetType"] == "SHOP_SLOT" && (covered || !game.state.is_prep()) {
        command["targets"] = json!([]);
        command["usable"] = json!(false);
    }
    if command["usable"] == true
        && let Some(skill) = command_skill(&game.gd, ps)
        && let Some(targets) = command["targets"].as_array_mut()
    {
        if can_arrange && !targets.is_empty() {
            let trial = scratch.as_ref().unwrap_or(game);
            targets.retain(|target| {
                let mut rng = game.rng.meta;
                trial.command_plan(&mut rng, seat, skill, target).is_some()
            });
        } else {
            targets.clear();
        }
        command["usable"] = Value::Bool(!targets.is_empty());
    }
    let refresh = if shop.free_refreshes > 0 {
        0.
    } else {
        game.gd.refresh_price()
    };
    let upgrade = (!closed && shop.level < game.gd.max_shop_level())
        .then(|| number(&shop.upgrade_price).max(0.));
    let mut view = Value::Object(Map::with_capacity(7));
    let page = || if closed { Value::Null } else { Value::Array(Vec::new()) };
    view["level"] = shop.level.into();
    view["slots"] = page();
    view["offer"] = offer.map_or(Value::Null, |o| json!({"source":o["source"],"slots":page(),"picks":o["picks"],"taken":o["taken"]}));
    view["frozen"] = json!((!covered).then_some(shop.frozen));
    view["refreshPrice"] = json!((!covered).then_some(refresh));
    view["freeRefreshes"] = json!((!covered).then_some(shop.free_refreshes));
    view["upgradePrice"] = json!(upgrade);
    Menu {
        shop: view,
        source,
        slots,
        command,
        // Both the action list and the observation follow board reading order.
        board: ps.board_order(),
        can_arrange,
    }
}

pub(super) fn options(
    game: &Match,
    seat: usize,
    menu: &Menu<'_>,
    legal: &mut Vec<Value>,
) -> Result<Value, String> {
    let ps = &game.players[seat];
    if !ps.personal_choice.is_null() {
        let personal = &ps.personal_choice;
        let id = personal["id"]
            .as_str()
            .ok_or("personal choice missing id")?;
        if personal["round"] != game.state.round {
            return Err("personal choice is from another round".into());
        }
        let cards = array(&personal["cards"])
            .iter()
            .map(|c| crate::choices::bounty_card(&game.gd, c))
            .collect::<Vec<_>>();
        for (i, card) in cards.iter().enumerate() {
            if card["enemyKey"]
                .as_str()
                .is_some_and(|e| game.gd.enemy(e).is_some())
            {
                legal.push(json!(["pickPersonalChoice", i, id]));
            }
        }
        return Ok(json!({"kind":"personal","id":id,"cards":cards}));
    }
    if let Some(draft) = ps.command_drafts.first() {
        let id = draft["id"].as_str().ok_or("command choice missing id")?;
        let draft_view = game.command_draft_view(seat);
        let cards = array(&draft_view["cards"]);
        if cards.len() != array(&draft["cards"]).len() {
            return Err("command choice contains an unknown skill".into());
        }
        for i in 0..cards.len() {
            legal.push(json!(["pickCommand", id, i]));
        }
        return Ok(json!({"kind":"command","id":id,"cards":cards}));
    }
    if super::can_end_prep(game, seat) {
        legal.push(json!(["end"]));
    }
    let reward = !ps.offers.is_empty();
    let action = if reward { "pickReward" } else { "buy" };
    for (i, slot) in menu.slots.iter().enumerate() {
        if let Some(slot) = slot
            && !slot.sold
            && slot.price <= ps.funds
            && game.validate_offered_piece(seat, &menu.source[i]).is_ok()
        {
            legal.push(json!([action, i]));
        }
    }
    if !reward {
        legal.push(json!(["freeze"]));
    }
    if menu.shop["refreshPrice"].as_f64().is_some_and(|price| price.trunc() <= ps.funds) {
        legal.push(json!(["refresh"]));
    }
    if menu.shop["upgradePrice"]
        .as_f64()
        .is_some_and(|cost| cost.trunc() <= ps.funds)
    {
        legal.push(json!(["levelUp"]));
    }
    if menu.command["usable"] == true {
        for target in array(&menu.command["targets"]) {
            legal.push(json!(["useCommand", menu.command["effectId"], target]));
        }
    }
    inventory(game, seat, menu, legal);
    Ok(Value::Null)
}

fn inventory(game: &Match, seat: usize, menu: &Menu<'_>, legal: &mut Vec<Value>) {
    let ps = &game.players[seat];
    let visible = || ps.hand.iter().chain(ps.visible_temp()).flatten();
    let operators = menu
        .board
        .iter()
        .map(|&(_, p)| p)
        .chain(visible())
        .filter(|p| p.kind == PieceKind::Chess)
        .collect::<Vec<_>>();
    for p in &operators {
        legal.push(json!(["sell", p.uid]));
    }
    for item in visible().filter(|p| p.kind == PieceKind::Item) {
        legal.push(json!(["destroy", item.uid]));
        for p in &operators {
            if game.can_equip(seat, item.uid, p.uid) {
                legal.push(json!(["equip", item.uid, p.uid]));
            } else {
                for old in p.items.iter().flatten() {
                    if game.can_equip_replacing(seat, item.uid, p.uid, Some(old.uid)) {
                        legal.push(json!(["equip", item.uid, p.uid, old.uid]));
                    }
                }
            }
        }
    }
}
