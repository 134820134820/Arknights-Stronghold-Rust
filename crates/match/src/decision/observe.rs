//! Projection of a match at a decision. Do not serialize Match/PlayerState:
//! they contain private hands, draw order and the random streams.

use super::{
    prep::Menu,
    rows::{Bond, Kind, Unit},
};
use crate::{
    board::{DeployMap, parse_key},
    bonds_meta::{bonds_with_gains, off_bond_counts, piece_bonds_for_record},
    effects_meta::effect_is_live,
    flow::settle::{count_leaks, perfect_normal},
    int,
    match_state::Match,
    player::movement::{DIRECTIONS, Drag},
    player_state::{Piece, PieceKind, PlayerState},
    truthy,
    waves::{bounty_spawns, preview_spawns},
};
use serde_json::{Map, Value, json};

fn unit<'a>(
    game: &'a Match,
    ps: &'a PlayerState,
    p: &'a Piece,
    tile: Option<(i32, i32)>,
) -> (Unit<'a>, &'a Value) {
    let gd = &game.gd;
    let rec = match p.kind {
        PieceKind::Chess => ps.chess(gd, &p.id),
        PieceKind::Token => ps.token(gd, &p.id),
        PieceKind::Item => gd.item(&p.id),
    }
    .unwrap_or(&Value::Null);
    let kind = match p.kind {
        PieceKind::Chess => Kind::Chess {
            bonds: piece_bonds_for_record(gd, Some(rec), p),
            sell_price: ps.sell_price_of(gd, p),
        },
        PieceKind::Token => Kind::Token {
            owner: p.owner_uid,
            count: p.count(),
        },
        PieceKind::Item => Kind::Item {
            on_equip: super::prep::equip_effect(rec),
        },
    };
    let visible = Unit {
        uid: p.uid,
        id: &p.id,
        kind,
        tile: tile.map(|(r, c)| (r, c, p.dir())),
        items: p
            .items
            .iter()
            .flatten()
            .map(|i| json!({"id":i.id,"uid":i.uid}))
            .collect(),
        tier: int(&rec["tier"]),
        golden: truthy(&rec["isGolden"]),
    };
    (visible, rec)
}

fn piece(game: &Match, ps: &PlayerState, p: &Piece, tile: Option<(i32, i32)>) -> Value {
    let gd = &game.gd;
    let (visible, rec) = unit(game, ps, p, tile);
    let mut out = visible.into_json(|out| {
        if p.kind != PieceKind::Item {
            let position = ps.placement_of(gd, p);
            out["position"] = json!(position.as_str());
            out["tileTypes"] = position
                .tile_types()
                .iter()
                .map(|t| json!(t.as_str()))
                .collect();
        }
    });
    match p.kind {
        PieceKind::Token => {
            out["ownerRange"] = json!(ps.summon_range(gd, p, None));
            out["ownerExcluded"] = json!(ps.summon_excluded(gd, p, None));
        }
        PieceKind::Chess => {
            out["equipCapacity"] = json!(gd.equip_slots(&p.id));
            out["loadout"] = ps.loadout_for(gd, rec);
            out["charId"] = ps.field_record(gd, rec)["charId"].clone();
            out["standIn"] = json!(ps.fields_stand_in(gd, rec));
            if let Some(pick) = ps.diy_pick_of(&p.id) {
                out["diy"] = json!(pick);
            }
        }
        PieceKind::Item => {}
    }
    out
}

fn bonds<'a>(game: &'a Match, ps: &PlayerState, ally: bool) -> Vec<Bond<'a>> {
    let owned = ps
        .pending_layer_gains
        .as_ref()
        .filter(|gains| !gains.is_empty())
        .map(|p| bonds_with_gains(&ps.bonds, p));
    let active = owned.as_ref().unwrap_or(&ps.bonds);
    let off = (!ally).then(|| off_bond_counts(&game.gd, ps));
    let mut rows = Vec::new();
    for id in &game.gd.bond_ids {
        if let Some(b) = active.get(id) {
            if (b.active || b.layers > 0. || !ally && b.count > 0)
                && let Some(rule) = game.gd.bond(id).filter(|r| r["isHide"] != true)
            {
                rows.push(Bond {
                    id,
                    count: b.count,
                    layers: b.layers,
                    no_stack: rule["noStack"] == true,
                    tier: b.tier,
                    active: b.active,
                    off: false,
                });
            }
        } else if let Some(count) = off.as_ref().and_then(|o| o.get(id)).filter(|&&n| n > 0)
            && let Some(rule) = game.gd.bond(id).filter(|r| r["isHide"] != true)
        {
            rows.push(Bond {
                id,
                count: *count,
                layers: ps.layers.get(id).copied().unwrap_or(0.),
                tier: 0,
                active: false,
                off: true,
                no_stack: rule["noStack"] == true,
            });
        }
    }
    rows
}

fn next_enemies(game: &Match, ps: &PlayerState) -> Result<Vec<Value>, String> {
    let state = &game.state;
    let (parsed, side) = if !state.boss_waves.is_null() {
        let Some(group) = state.boss_group_of(ps) else {
            return Ok(Vec::new());
        };
        (state.boss_waves.parsed(group.index), Some(group.side))
    } else if !state.wave.is_null() {
        (state.wave.parsed(0), None)
    } else {
        return Ok(Vec::new());
    };
    let wave = parsed.map_err(|e| format!("invalid wave preview: {e}"))?;
    let bounties = bounty_spawns(
        &game.gd,
        state.round,
        wave,
        &ps.bounties,
        &ps.player_id,
        side,
    );
    Ok(preview_spawns(wave.spawns.iter().chain(&bounties)))
}

fn command_marks(game: &Match, ps: &PlayerState) -> Vec<Value> {
    ps.command_marks
        .iter()
        .filter(|mark| effect_is_live(mark, game.state.round))
        .map(|mark| {
            let mut visible = json!({});
            for key in [
                "uid", "tag", "row", "col", "enemyId", "coin", "count", "slot", "heal",
            ] {
                if let Some(value) = mark.get(key) {
                    visible[key] = value.clone();
                }
            }
            if let Some(id) = mark["healPlayerId"].as_str() {
                visible["healSeat"] = json!(game.players.iter().position(|p| p.player_id == id));
            }
            visible
        })
        .filter(|v| v.as_object().is_some_and(|m| !m.is_empty()))
        .collect()
}

// The ready prompt tells the player that something will expire. Contents
// and queue length are hidden. Use the same deadline as Match::resolve_temp.
fn overflow_warning(game: &Match, seat: usize) -> Option<bool> {
    let ps = &game.players[seat];
    if game.ready_gate(seat, true).is_err() {
        return None;
    }
    Some(
        ps.temp_pieces()
            .any(|p| ps.temp_due(p.uid) <= f64::from(ps.preps_ended)),
    )
}

// Keep the cartesian product of pieces, tiles and directions off the wire.
// Iterating the visible inventory also prevents addressing a hidden overflow UID.
fn moves(
    game: &Match,
    ps: &PlayerState,
    map: &DeployMap,
    board: &[(&Piece, (i32, i32))],
) -> Vec<Value> {
    let occupants = map
        .iter()
        .map(|(cell, _)| board.iter().position(|(_, at)| at == cell))
        .collect::<Vec<_>>();
    // A board unit can be swapped with several others. Compute each reach once.
    let drags = board
        .iter()
        .map(|&(p, cell)| Drag::new(ps, &game.gd, map, game.state.round, p, Some(cell)))
        .collect::<Vec<_>>();
    let row = |p: &Piece, drag: &Drag, withdraw: bool| {
        let mut row = Value::Object(Map::with_capacity(4));
        row["uid"] = Value::from(p.uid);
        row["mask"] = map
            .iter()
            .zip(&occupants)
            .map(|(&cell, &index)| Value::from(drag.mask_against(cell, index.map(|i| &drags[i]))))
            .collect();
        row["withdraw"] = Value::Bool(withdraw);
        row["handMask"] = Value::from(ps.hand_mask(p));
        row
    };
    let mut rows = Vec::with_capacity(board.len() + ps.hand.len());
    for (i, &(p, _)) in board.iter().enumerate() {
        if p.kind != PieceKind::Item {
            rows.push(row(p, &drags[i], ps.withdraw_slot(p).is_some()));
        }
    }
    for p in ps
        .hand
        .iter()
        .chain(ps.visible_temp())
        .flatten()
        .filter(|p| p.kind != PieceKind::Item)
    {
        let drag = Drag::new(ps, &game.gd, map, game.state.round, p, None);
        rows.push(row(p, &drag, false));
    }
    rows
}

pub(super) fn public<'a>(
    game: &'a Match,
    seat: usize,
    mut menu: Menu<'a>,
    choice: Value,
) -> Result<Value, String> {
    let state = &game.state;
    let ps = &game.players[seat];
    let row = |pieces: &[Option<Piece>]| {
        pieces
            .iter()
            .map(|s| s.as_ref().map_or(Value::Null, |p| piece(game, ps, p, None)))
            .collect::<Value>()
    };
    let placed = menu
        .board
        .into_iter()
        .map(|(key, p)| Ok((p, parse_key(key).ok_or("invalid board coordinate")?)))
        .collect::<Result<Vec<_>, String>>()?;
    let can_arrange = menu.can_arrange;
    let mut map = game.deploy_map_for(ps, None);
    if !ps.command_marks.is_empty() {
        map.retain(|(at, _)| !ps.deployment_blocked(state.round, *at));
    }

    // Move the completed subtrees into the view. Nesting them in json! would
    // serialize each piece and tile into another Value before returning it.
    let mut me = Value::Object(Map::with_capacity(24));
    me["seat"] = Value::from(seat);
    me["lp"] = Value::from(ps.lp);
    me["funds"] = Value::from(ps.funds);
    me["pendingFunds"] = Value::from(ps.pending_funds);
    me["strategy"] = json!(ps.band_id);
    let item_income: f64 = ps
        .effects
        .iter()
        .filter(|e| {
            e["key"] == "effect:builtin_round_coin"
                && e["iconKind"] == "item"
                && e["hidden"] != true
        })
        .map(|e| crate::number(&e["params"]["count"]).max(0.))
        .fold(0., |sum, coins| sum + coins);
    me["itemIncome"] = json!(item_income);
    super::rows::write_slots(&mut menu.shop, menu.slots);
    me["hand"] = row(&ps.hand);
    me["board"] = placed
        .iter()
        .map(|&(p, tile)| piece(game, ps, p, Some(tile)))
        .collect();
    me["temp"] = row(ps.visible_temp());
    me["overflowWarning"] = json!(overflow_warning(game, seat));
    me["bonds"] = bonds(game, ps, false)
        .into_iter()
        .map(Bond::into_json)
        .collect();
    me["deployCap"] = json!(ps.deploy_cap(&game.gd));
    me["lineupReads"] = json!(ps.lineup_reads);
    me["deployField"] = json!(state.deploy_field_of(ps));
    me["canArrange"] = json!(can_arrange);
    me["moves"] = Value::Array(if can_arrange {
        moves(game, ps, &map, &placed)
    } else {
        Vec::new()
    });
    me["deployMap"] = map
        .iter()
        .map(|((r, c), pos)| json!({"row":r,"col":c,"position":pos.as_str()}))
        .collect();
    me["directions"] = json!(DIRECTIONS);
    me["diyBring"] = json!(ps.diy_bring);
    me["roundGained"] = json!(ps.round.get("gainedChess"));
    me["perfectStreak"] = json!(ps.stats.get("perfectStreak"));
    me["shop"] = menu.shop;
    me["command"] = menu.command;
    let allies = game
        .players
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != seat)
        .map(|(i, p)| {
            let mut ally = json!({"seat":i,"lp":p.lp,"alive":p.alive,"strategy":p.band_id,
                "shopLevel":p.shop.level,"boardCount":p.deploy_count()});
            ally["bonds"] = bonds(game, p, true)
                .into_iter()
                .map(Bond::into_json)
                .collect();
            ally
        })
        .collect::<Vec<_>>();
    let tactics = ps
        .effects
        .iter()
        .filter(|e| {
            e["hidden"] != true && matches!(e["iconKind"].as_str(), Some("choice" | "team"))
        })
        .map(|e| {
            json!({"id":e["data"]["effectId"],"name":e["name"],"desc":e["desc"],
            "team":e["iconKind"] == "team","counter":e["counter"]})
        })
        .collect::<Vec<_>>();
    let active = ps
        .bounties
        .iter()
        .map(|b| {
            let c = &b["card"];
            json!({"id":c["effectId"],"enemyKey":c["enemyKey"],"count":c["count"],
            "roundsLeft":b["roundsLeft"],"payout":c["payout"],"coin":c["coin"]})
        })
        .collect::<Vec<_>>();
    let last = state.last_results.iter().find(|(id,_)|id == &ps.player_id).map(|(_,v)| {
        let round = state.round - 1;
        // Boss success also depends on the shared field, absent from a seat result.
        let normal = !game.gd.is_leader_round(round);
        json!({"round":round,"leaks":count_leaks(v),"perfect":normal.then(|| perfect_normal(v))})
    });
    let mut disabled = state
        .disabled_bonds
        .iter()
        .chain(&state.static_inactive_bonds)
        .collect::<Vec<_>>();
    disabled.sort();
    disabled.dedup();
    let boss = if Some(state.round) == game.gd.hidden_round() {
        &state.hidden_boss_id
    } else {
        &state.boss_id
    };
    let mut out = json!({"round":state.round,"modeId":state.mode_id,"seatCount":game.players.len(),
        "map":state.stage_id,"boss":boss,"factions":state.factions,"disabledBonds":disabled});
    if let Some(share) = game.team_share {
        out["teamShare"] = json!(share);
    }
    out["nextEnemies"] = Value::Array(next_enemies(game, ps)?);
    out["activeBounties"] = Value::Array(active);
    out["lastBattle"] = last.unwrap_or(Value::Null);
    out["activeTactics"] = Value::Array(tactics);
    out["commandMarks"] = Value::Array(command_marks(game, ps));
    out["allies"] = Value::Array(allies);
    out["self"] = me;
    out["choice"] = choice;
    Ok(out)
}
