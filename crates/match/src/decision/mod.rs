//! Public player input at a paused decision.
//!
//! `view` returns two fields.
//! - `observation` contains the current seat's shop, pieces, public ally panel,
//!   wave preview and pending `choice`. An empty slot stays null. Array indices
//!   are zero-based. Piece UIDs stay stable while a piece moves between slots.
//!   The page of a `card` draft covers the shop. `self.shop` then has its level
//!   and a waiting reward without the goods. The rest is null.
//!   `self.overflowWarning` reports the ready confirmation (null if unknown).
//!   `self.lineupReads` grows when an effect looked at the board or its active bonds.
//!   Hidden overflow never adds usable item IDs or a count to the observation.
//! - `legal` contains menu actions for `Flow::step`. Submit one array verbatim.
//!   The order carries no priority. A new view supersedes all previous choices.
//!
//! For positioning, `observation.self.canArrange`, `deployMap`, `deployCap`,
//! `directions` and `moves` describe single actions. `Match::plan_move` checks
//! a board drag or reserve reorder against those rules. `Match::plan_layout`
//! validates a complete request without enumerating every possible board.
//! Match each deployMap cell's position against the piece's tileTypes. A
//! ranged piece can usually also stand on a melee tile. Check summons separately.

mod observe;
mod prep;
mod rows;
#[cfg(test)]
mod tests;

use crate::{
    array,
    choices::card_view,
    flow::phases::DecisionKind,
    match_state::{Match, Phase},
};
use serde_json::{Value, json};

impl DecisionKind {
    /// Public phase names shared by all external adapters.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::BondGroup => "bond",
            Self::InfoReady => "info",
            Self::Band => "band",
            Self::DiyBring => "diy",
            Self::Card => "card",
            Self::Prep => "prep",
        }
    }
}

impl std::str::FromStr for DecisionKind {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        [
            Self::BondGroup,
            Self::InfoReady,
            Self::Band,
            Self::DiyBring,
            Self::Card,
            Self::Prep,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == value)
        .ok_or_else(|| format!("unknown decision phase {value:?}"))
    }
}

/// The caller passes the seat and kind returned by `Flow::advance`. The result never contains
/// a match snapshot or an unfiltered player object.
pub fn view(game: &Match, seat: usize, kind: DecisionKind) -> Result<Value, String> {
    use DecisionKind::*;
    let ps = game.players.get(seat).ok_or("unknown seat")?;
    let state = &game.state;
    if state.ended || !ps.alive || ps.left {
        return Err("inactive seat or match".into());
    }

    let mut legal = Vec::new();
    let menu = prep::menu(game, seat, kind == Card);
    let choice = match (kind, state.phase) {
        (BondGroup, Phase::InfoCheck) => {
            let choice = state
                .bond_choice
                .as_ref()
                .filter(|v| v.picked.is_none())
                .ok_or("no pending bond choice")?;
            for i in 0..choice.groups.len() {
                legal.push(json!(["pickBondGroup", i]));
            }
            json!({"kind":"bond","groups":choice.groups})
        }
        (InfoReady, Phase::InfoCheck)
            if !ps.info_ready
                && !state
                    .bond_choice
                    .as_ref()
                    .is_some_and(|b| b.picked.is_none()) =>
        {
            legal.push(json!(["infoReady"]));
            json!({"kind":"info"})
        }
        (Band, Phase::BandDraft) => {
            let draft = &state.draft;
            let order = draft_order(game, seat, draft)?;
            for id in game.gd.band_ids() {
                if !game.band_taken(seat, id) {
                    legal.push(json!(["pickBand", id]));
                }
            }
            if game.can_skip_band(seat) {
                legal.push(json!(["skipBand"]));
            }
            let picks = game
                .players
                .iter()
                .enumerate()
                .filter_map(|(index, p)| {
                    let strategy = draft["picks"][&p.player_id].as_str()?;
                    Some(json!({"seat":index,"strategy":strategy}))
                })
                .collect::<Vec<_>>();
            json!({"kind":"band","order":order,"idx":draft["idx"],"picks":picks,
                "skipsLeft":draft["skipsLeft"][&ps.player_id]})
        }
        (DiyBring, Phase::CustomCheck) if ps.diy_bring.is_none() => diy(game, seat, &mut legal)?,
        (Card, Phase::SpDraft) => {
            let draft = &state.sp;
            let order = draft_order(game, seat, draft)?;
            let mut taken = Vec::new();
            let cards = array(&draft["cards"]);
            for (i, card) in cards.iter().enumerate() {
                if game.sp_card_available(card) {
                    legal.push(json!(["pickCard", i]));
                }
                if !draft["taken"][i.to_string()].is_null() {
                    taken.push(i);
                }
            }
            let cards = cards.iter().map(card_view).collect::<Vec<_>>();
            json!({"kind":"card","family":draft["family"],"cards":cards,
                "order":order,"idx":draft["idx"],"taken":taken})
        }
        (Prep, Phase::Prep) if !ps.ready => prep::options(game, seat, &menu, &mut legal)?,
        _ => {
            return Err(format!(
                "no {kind:?} decision for seat {seat} in {:?}",
                state.phase
            ));
        }
    };
    if legal.is_empty() {
        return Err(format!("no legal actions for {kind:?}, seat {seat}"));
    }
    let observation = observe::public(game, seat, menu, choice)?;
    let mut out = Value::Object(serde_json::Map::with_capacity(7));
    out["observation"] = observation;
    out["legal"] = Value::Array(legal);
    Ok(out)
}

/// One seat's observation right after an action, also between decisions. Outside preparation it has no choice.
pub fn after_action(game: &Match, seat: usize) -> Result<Value, String> {
    let menu = prep::menu(game, seat, false);
    let choice = if game.state.is_prep() && !game.players[seat].ready {
        prep::options(game, seat, &menu, &mut vec![])?
    } else {
        Value::Null
    };
    observe::public(game, seat, menu, choice)
}

/// Test the same ready gate used by the public menu without building a view.
fn can_end_prep(game: &Match, seat: usize) -> bool {
    game.ready_gate(seat, true).is_ok()
}

// Replace player IDs with stable seat numbers. A draft joined midway keeps null for earlier turns whose order was
// not seen.
fn draft_order(game: &Match, seat: usize, draft: &Value) -> Result<Vec<Option<usize>>, String> {
    let ids = array(&draft["order"]);
    let turn = draft["idx"].as_u64().ok_or("missing draft turn")? as usize;
    let id = &game.players[seat].player_id;
    if ids.get(turn).and_then(Value::as_str) != Some(id) || !draft["picks"][id].is_null() {
        return Err("not this seat's turn to draft".into());
    }
    ids.iter()
        .map(|id| {
            if id.is_null() {
                return Ok(None);
            }
            game.players
                .iter()
                .position(|p| p.player_id == *id)
                .map(Some)
                .ok_or_else(|| "unknown seat in draft order".to_owned())
        })
        .collect()
}

// A pick is an unordered subset of the account's configured slots. Extend
// existing sets in slot order, so e.g. [A,B] and [B,A] are never two actions.
fn diy(game: &Match, seat: usize, legal: &mut Vec<Value>) -> Result<Value, String> {
    let ps = &game.players[seat];
    let limits = game.gd.diy_bring_limits().ok_or("DIY bring disabled")?;
    let mut slots = Vec::new();
    let mut sets = vec![Vec::<&str>::new()];
    for id in ps.diy.keys().filter(|id| game.can_bring_diy(seat, id)) {
        let tier = game.gd.tier_of(id);
        let limit = limits.get(&tier).copied().unwrap_or(0) as usize;
        slots.push(json!({"id":id,"tier":tier,"pick":ps.diy_pick_of(id)}));
        for i in 0..sets.len() {
            if sets[i]
                .iter()
                .filter(|s| game.gd.tier_of(s) == tier)
                .count()
                < limit
            {
                let mut more = sets[i].clone();
                more.push(id);
                sets.push(more);
            }
        }
    }
    legal.extend(sets.into_iter().map(|ids| json!(["pickDiy", ids])));
    Ok(json!({"kind":"diy","slots":slots,"limits":limits}))
}
