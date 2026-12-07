use crate::{
    band_commands::{command_skill, skill_rows},
    board::{self, FIELD, legal_tiles},
    builtin_meta::{art_bounties, item_handler_keys},
    flow::phases::{Decision, DecisionKind, Flow},
    int,
    match_state::Match,
    number,
    player::{common::TEMP_SIZE, items::art_targets, pieces::Area},
    player_state::PieceKind,
    truthy,
};
use serde_json::{Value, json};
use simcore_season::array;

const DIRS: [&str; 4] = ["RIGHT", "UP", "DOWN", "LEFT"];

fn diy_actions<'a>(slots: impl Iterator<Item = (&'a String, i32, i32)>) -> Vec<Value> {
    // Extend only legal prefixes. Appending in slot order also preserves action ordering.
    let mut sets: Vec<Vec<(&String, i32)>> = vec![vec![]];
    for (id, tier, limit) in slots.filter(|(_, _, limit)| *limit > 0) {
        for i in 0..sets.len() {
            if sets[i].iter().filter(|(_, t)| *t == tier).count() < limit as usize {
                let mut next = sets[i].clone();
                next.push((id, tier));
                sets.push(next);
            }
        }
    }
    sets.into_iter()
        .map(|s| {
            json!([
                "pickDiy",
                s.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
            ])
        })
        .collect()
}

pub(crate) fn actions(flow: &Flow, d: Decision) -> Vec<Value> {
    let m = &flow.game;
    let ps = &m.players[d.seat];
    match d.kind {
        DecisionKind::BondGroup => vec![json!(["pickBondGroup", 0]), json!(["pickBondGroup", 1])],
        DecisionKind::InfoReady => vec![json!(["infoReady"])],
        DecisionKind::Band => {
            let mut out: Vec<_> =
                m.gd.band_ids()
                    .into_iter()
                    .filter(|b| m.gd.band_allowed(b) && !flow.band_taken(d.seat, b))
                    .map(|b| json!(["pickBand", b]))
                    .collect();
            if flow.can_skip_band(d.seat) {
                out.push(json!(["skipBand"]));
            }
            out
        }
        DecisionKind::Card => flow
            .available_sp_cards()
            .into_iter()
            .map(|i| json!(["pickCard", i]))
            .collect(),
        DecisionKind::DiyBring => {
            let Some(limits) = m.gd.diy_bring_limits() else {
                return vec![];
            };
            diy_actions(
                ps.diy
                    .keys()
                    .filter(|id| !ps.diy_banned.contains(id))
                    .map(|id| {
                        let tier = m.gd.tier_of(id);
                        (id, tier, limits.get(&tier).copied().unwrap_or(0))
                    }),
            )
        }
        DecisionKind::Prep => prep_actions(m, d.seat),
    }
}

fn prep_actions(m: &Match, seat: usize) -> Vec<Value> {
    let ps = &m.players[seat];
    let mut out = Vec::new();
    if ps.alive
        && m.state.is_prep()
        && ps.personal_choice.is_null()
        && ps.command_drafts.is_empty()
        && ps.temp_empty(&m.gd)
    {
        out.push(json!(["end"]));
    }
    if m.gate(seat).is_err() {
        return out;
    }
    let shop_open = !m.restrict_shop_during_offers || ps.offers.is_empty();
    if shop_open {
        if ps.shop.free_refreshes > 0 || ps.funds >= m.gd.refresh_price().trunc().max(0.) {
            out.push(json!(["refresh"]));
        }
        out.push(json!(["freeze"]));
    }
    if ps.shop.level < m.gd.max_shop_level()
        && ps.funds >= number(&ps.shop.upgrade_price).trunc().max(0.)
    {
        out.push(json!(["levelUp"]));
    }
    // Price hooks write the quote into their event. Evaluate all slots on one isolated view.
    let mut quotes = None;
    for (i, row) in ps.shop.slots.iter().enumerate() {
        if (shop_open || row["kind"] == "item")
            && !truthy(&row["sold"])
            && m.validate_offered_piece(seat, row).is_ok()
        {
            let scratch = quotes.get_or_insert_with(|| m.clone());
            scratch.rng = m.rng.clone();
            if ps.funds >= scratch.price_of(seat, row) {
                out.push(json!(["buy", i]));
            }
        }
    }
    if let Some(reward) = ps.offers.first() {
        for i in 0..array(&reward["slots"]).len() {
            if m.reward_terms(seat, i).is_ok() {
                out.push(json!(["pickReward", i]));
            }
        }
    }
    if let Some(draft) = ps.command_drafts.first().filter(|d| d["id"].is_string()) {
        for (i, card) in array(&draft["cards"]).iter().enumerate() {
            if card.is_string() && skill_rows(&m.gd).any(|s| s["effectId"] == *card) {
                out.push(json!(["pickCommand", draft["id"], i]));
            }
        }
    }
    let choice = &ps.personal_choice;
    if choice["id"].is_string() && choice["round"] == m.state.round {
        for (i, card) in array(&choice["cards"]).iter().enumerate() {
            if card["enemyKey"]
                .as_str()
                .is_some_and(|id| m.gd.enemy(id).is_some())
            {
                out.push(json!(["pickPersonalChoice", i, choice["id"]]));
            }
        }
    }
    let command = m.command_view(seat);
    if command["usable"] == true
        && let Some(skill) = command_skill(&m.gd, ps)
    {
        // Planning reads the pools and draws from the meta RNG. Each target sees the same draw.
        let scratch = quotes.get_or_insert_with(|| m.clone());
        scratch.sync_command(seat);
        let synced = scratch.command_view(seat);
        if synced["usable"] == true && synced["effectId"] == command["effectId"] {
            for target in array(&command["targets"]) {
                scratch.rng.meta = m.rng.meta;
                if array(&synced["targets"]).contains(target)
                    && scratch.command_plan(seat, skill, target).is_some()
                {
                    out.push(json!(["useCommand", command["effectId"], target]));
                }
            }
        }
    }
    let pieces: Vec<_> = ps
        .board
        .iter()
        .map(|(_, p)| p)
        .chain(ps.hand.iter().flatten())
        .chain(ps.temp.iter().flatten())
        .collect();
    let map = m.deploy_map_for(ps, None);
    for &p in &pieces {
        let uid = p.uid;
        let loc = ps.find(uid).expect("piece is in player inventory");
        if p.kind == PieceKind::Chess {
            out.push(json!(["sell", uid]));
            if m.state.rules["unequip"] == "allow"
                && (ps.hand_slot(&m.gd, PieceKind::Item).is_some()
                    || !ps.equip_hand(&m.gd) && ps.temp.iter().take(TEMP_SIZE).any(Option::is_none))
            {
                for worn in p.items.iter().flatten() {
                    out.push(json!(["unequip", worn.uid]));
                }
            }
        }
        for i in 0..ps.hand.len() {
            if m.hand_move_check(seat, &map, loc, p, i).is_ok() {
                out.push(json!(["move",uid,{"area":"hand","idx":i}]));
            }
        }
        if p.kind != PieceKind::Item {
            for tile in legal_tiles(&map, ps.placement_of(&m.gd, p)) {
                if m.board_move_check(seat, &map, loc, p, tile).is_err() {
                    continue;
                }
                let turning = p.kind == PieceKind::Chess
                    && matches!(loc.area,Area::Board(i) if board::parse_key(&ps.board[i].0)==Some(tile));
                for dir in DIRS {
                    if !turning || dir == p.dir() || ps.room_for_out_of_range(&m.gd, p, tile, dir) {
                        out.push(
                            json!(["move",uid,{"area":"board","row":tile.0,"col":tile.1},dir]),
                        );
                    }
                }
            }
            continue;
        }
        out.push(json!(["destroy", uid]));
        if ps.equip_hand(&m.gd) && matches!(loc.area, Area::Temp(_)) {
            for i in 0..TEMP_SIZE {
                out.push(json!(["move",uid,{"area":"temp","idx":i}]));
            }
        }
        let Some(rec) = m.gd.item(&p.id) else {
            continue;
        };
        let keys = item_handler_keys(&m.gd, &p.id);
        if rec["itemType"] == "EQUIP" {
            for target in pieces.iter().filter(|q| q.kind == PieceKind::Chess) {
                if !m.can_equip(seat, uid, target.uid) {
                    continue;
                }
                out.push(json!(["equip", uid, target.uid]));
                for old in target.items.iter().flatten() {
                    out.push(json!(["equip", uid, target.uid, old.uid]));
                }
            }
        } else if rec["itemType"] == "MAGIC"
            && !keys.is_empty()
            && ps.round.get("arts").and_then(int).unwrap_or(0) < m.gd.max_arts_per_round()
        {
            if keys.contains(&"trap_create_self_choice")
                && art_bounties(&m.gd, rec).next().is_none()
            {
                continue;
            }
            let copy = keys.contains(&"trap_copy_front_char");
            let [r0, r1, c0, c1] = FIELD;
            for r in r0..=r1 {
                for c in c0..=c1 {
                    for dir in DIRS {
                        if !copy
                            || art_targets(ps, rec, (r, c), dir)
                                .iter()
                                .find(|q| q.kind == PieceKind::Chess)
                                .is_some_and(|q| m.acquirable_chess(seat, &q.id).is_some())
                        {
                            out.push(json!(["useArt", uid, r, c, dir]));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Check the public wire form. The engine checks the selected operation's rules.
pub(crate) fn canonical_action(flow: &Flow, d: Decision, action: &Value) -> bool {
    let Some(parts) = action.as_array() else {
        return false;
    };
    let cmd = action[0].as_str().unwrap_or("");
    let dir = |v: &Value| v.as_str().is_some_and(|v| DIRS.contains(&v));
    let ps = &flow.game.players[d.seat];
    match (d.kind, cmd, parts.as_slice()) {
        (DecisionKind::InfoReady, "infoReady", [_]) => true,
        (DecisionKind::Band, "skipBand", [_]) => true,
        (DecisionKind::Band, "pickBand", [_, band]) => band.is_string(),
        (DecisionKind::BondGroup, "pickBondGroup", [_, i])
        | (DecisionKind::Card, "pickCard", [_, i]) => i.is_u64(),
        (DecisionKind::DiyBring, "pickDiy", [_, v]) => v.as_array().is_some_and(|slots| {
            let mut order = ps.diy.keys();
            slots
                .iter()
                .all(|slot| slot.as_str().is_some_and(|id| order.any(|k| k == id)))
        }),
        (DecisionKind::Prep, "refresh" | "freeze" | "end" | "levelUp", [_]) => true,
        (DecisionKind::Prep, "buy" | "sell" | "destroy" | "unequip" | "pickReward", [_, i]) => {
            i.is_u64()
        }
        (DecisionKind::Prep, "pickCommand", [_, id, i]) => id.is_string() && i.is_u64(),
        (DecisionKind::Prep, "pickPersonalChoice", [_, i, id]) => i.is_u64() && id.is_string(),
        (DecisionKind::Prep, "useCommand", [_, id, target]) => id.is_string() && target.is_object(),
        (DecisionKind::Prep, "equip", [_, i, u]) => i.is_u64() && u.is_u64(),
        (DecisionKind::Prep, "equip", [_, i, u, r]) => i.is_u64() && u.is_u64() && r.is_u64(),
        (DecisionKind::Prep, "move", [_, uid, to]) => {
            uid.is_u64()
                && to.as_object().is_some_and(|o| o.len() == 2)
                && matches!(to["area"].as_str(), Some("hand" | "temp"))
                && to["idx"].is_u64()
        }
        (DecisionKind::Prep, "move", [_, uid, to, facing]) => {
            uid.is_u64()
                && dir(facing)
                && to.as_object().is_some_and(|o| o.len() == 3)
                && to["area"] == "board"
                && to["row"].is_u64()
                && to["col"].is_u64()
        }
        (DecisionKind::Prep, "useArt", [_, uid, r, c, facing]) => {
            uid.is_u64() && r.is_u64() && c.is_u64() && dir(facing)
        }
        _ => false,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gamedata::GameData,
        match_state::{Match, MatchOptions, Phase},
    };
    use std::sync::Arc;

    #[test]
    fn diy_large_roster_with_one_slot_per_tier() {
        let ids: Vec<_> = (0..128).map(|i| i.to_string()).collect();
        assert_eq!(diy_actions(ids.iter().map(|id| (id, 2, 1))).len(), 129);
        assert_eq!(
            diy_actions(ids.iter().map(|id| (id, 2, 0))),
            vec![json!(["pickDiy", []])]
        );
    }

    #[test]
    fn pending_drafts_expose_only_resolvable_choices_and_hold_ready() {
        let gd = GameData::new(
            Arc::new(json!({"enemies":{"enemy":{}},
            "bands":{"band":{"skills":[{"effectId":"skill","type":"PASSIVE","cost":0}]}}})),
            "",
        );
        let seat = serde_json::from_value(json!({"playerId":"p","seat":0})).unwrap();
        let mut flow =
            Flow::new(Match::new(Arc::new(gd), MatchOptions::default(), vec![seat]).unwrap())
                .unwrap();
        flow.game.state.phase = Phase::Prep;
        let ps = &mut flow.game.players[0];
        ps.command = json!({"records":{}});
        ps.command_drafts
            .push(json!({"id":"cmd","cards":["unknown","skill"]}));
        ps.personal_choice =
            json!({"id":"choice","round":0,"cards":[{"enemyKey":"missing"},{"enemyKey":"enemy"}]});
        flow.request(0, DecisionKind::Prep);
        let d = flow.decision.unwrap();
        let legal = actions(&flow, d);
        assert!(legal.contains(&json!(["pickCommand", "cmd", 1])));
        assert!(!legal.contains(&json!(["pickCommand", "cmd", 0])));
        assert!(legal.contains(&json!(["pickPersonalChoice", 1, "choice"])));
        assert!(!legal.contains(&json!(["pickPersonalChoice", 0, "choice"])));
        assert!(!legal.contains(&json!(["end"])));
        flow.step(d.id, &json!(["pickCommand", "cmd", 1])).unwrap();
        flow.step(
            flow.decision.unwrap().id,
            &json!(["pickPersonalChoice", 1, "choice"]),
        )
        .unwrap();
        assert!(actions(&flow, flow.decision.unwrap()).contains(&json!(["end"])));
        assert_eq!(flow.game.players[0].bounties.len(), 1);
    }

    #[test]
    fn full_slot_consumable_is_refused_in_check_exec_and_actions() {
        use crate::player::placement::MoveError;
        use crate::player_state::Piece;
        let gd = GameData::new(
            Arc::new(json!({
                "chess": {"op_a": {"tier": 1, "equipSlots": 2}},
                "items": {
                    "eq_1": {"itemType": "EQUIP", "kind": "equip"},
                    "eq_2": {"itemType": "EQUIP", "kind": "equip"},
                    "doll": {
                        "itemType": "EQUIP",
                        "kind": "consume_on_equip",
                        "buffs": [{"key": "use_equip_next_gold"}]
                    }
                }
            })),
            "",
        );
        let seat = serde_json::from_value(json!({"playerId":"p","seat":0})).unwrap();
        let mut flow =
            Flow::new(Match::new(Arc::new(gd), MatchOptions::default(), vec![seat]).unwrap())
                .unwrap();
        flow.game.state.phase = Phase::Prep;
        let mk = |uid: u64, kind: &str, id: &str| -> Piece {
            serde_json::from_value(json!({
                "uid": uid,
                "kind": kind,
                "id": id,
                "poolCopies": 1,
                "boughtRound": 1,
                "meta": {}
            }))
            .unwrap()
        };
        let eq1 = mk(10, "item", "eq_1");
        let eq2 = mk(11, "item", "eq_2");
        let mut op = mk(1, "chess", "op_a");
        op.items = Some(vec![eq1]);
        let doll = mk(20, "item", "doll");
        flow.game.players[0].board.push(("0,0".into(), op));
        flow.game.players[0].hand[0] = Some(doll);
        flow.request(0, DecisionKind::Prep);

        // With a free slot, the consumable doll is accepted and enumerated.
        assert!(flow.game.can_equip(0, 20, 1));
        assert!(actions(&flow, flow.decision.unwrap()).contains(&json!(["equip", 20, 1])));

        // Once both slots are occupied, check, execution, and legal action enumeration all refuse it.
        flow.game.players[0].board[0]
            .1
            .items
            .as_mut()
            .unwrap()
            .push(eq2);
        assert!(!flow.game.can_equip(0, 20, 1));
        assert_eq!(
            flow.game.equip(0, 20, 1, None),
            Err(MoveError("BAD_TARGET", Some("equip slots full")))
        );
        assert_eq!(
            flow.game.equip(0, 20, 1, Some(10)),
            Err(MoveError("BAD_TARGET", Some("equip slots full")))
        );
        let held: Vec<_> = flow.game.players[0].board[0]
            .1
            .items
            .iter()
            .flatten()
            .map(|p| p.uid)
            .collect();
        assert_eq!(held, vec![10, 11]);
        assert!(
            flow.game.players[0].hand[0]
                .as_ref()
                .is_some_and(|p| p.uid == 20)
        );
        let legal = actions(&flow, flow.decision.unwrap());
        assert!(
            !legal
                .iter()
                .any(|a| a.get(0) == Some(&json!("equip")) && a.get(1) == Some(&json!(20)))
        );
    }
}
