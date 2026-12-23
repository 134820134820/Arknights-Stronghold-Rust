//! Rebuild the open choice page. Earlier picks of other players come from the view, never from a simulated draft.
use super::field;
use serde_json::{Map, Value, json};
use simcore_match::{
    flow::phases::DecisionKind,
    match_state::{Match, Phase},
    pool::BondChoice,
};
use std::collections::BTreeSet;

pub fn read(game: &mut Match, seat: usize, choice: &Value) -> Result<DecisionKind, String> {
    use DecisionKind::*;
    let name = if choice.is_null() {
        "prep"
    } else {
        field::<&str>(choice, "kind")?
    };
    let kind = match name {
        "personal" | "command" => Prep,
        _ => name.parse()?,
    };
    if (game.state.round > 0) != matches!(kind, Card | Prep) {
        return Err(
            "opening prompts require round 0, card and prep require a positive round".into(),
        );
    }
    game.state.phase = match kind {
        BondGroup => {
            let groups: [Vec<String>; 2] = field(choice, "groups")?;
            let mut known = BTreeSet::new();
            if !game.gd.is_solo()
                || groups
                    .iter()
                    .any(|group| group.len() != game.gd.bans(&game.gd.difficulty()).0 as usize)
                || groups.iter().flatten().any(|id| {
                    !known.insert(id)
                        || game.gd.bond(id).is_none_or(|b| b["isCore"] != true)
                        || game.state.disabled_bonds.contains(id)
                })
            {
                return Err("invalid or incomplete bond groups".into());
            }
            game.state.bond_choice = Some(BondChoice {
                groups,
                picked: None,
            });
            Phase::InfoCheck
        }
        InfoReady => Phase::InfoCheck,
        Band => {
            let (order, idx) = order(game, seat, choice)?;
            let mut picks = Map::new();
            let mut taken = BTreeSet::new();
            for pick in crate::rows(choice, "picks")? {
                let chosen: usize = field(pick, "seat")?;
                let band: &str = field(pick, "strategy")?;
                let player = game
                    .players
                    .get(chosen)
                    .ok_or("unknown seat in band picks")?;
                if !game.gd.band_allowed(band)
                    || order[idx..].contains(&Some(player.player_id.as_str()))
                    || !taken.insert(band)
                    || picks
                        .insert(player.player_id.clone(), json!(band))
                        .is_some()
                {
                    return Err("invalid previous band pick".into());
                }
            }
            if picks.len() != idx
                || order[..idx]
                    .iter()
                    .flatten()
                    .any(|&id| !picks.contains_key(id))
            {
                return Err("missing previous band picks".into());
            }
            let skips: u32 = field(choice, "skipsLeft")?;
            let name = &game.players[seat].player_id;
            game.state.draft =
                json!({"order":order,"idx":idx,"picks":picks,"skipsLeft":{name:skips}});
            Phase::BandDraft
        }
        DiyBring => Phase::CustomCheck,
        Card => {
            let (order, idx) = order(game, seat, choice)?;
            let mut cards: Vec<Value> = field(choice, "cards")?;
            for (i, card) in cards.iter_mut().enumerate() {
                let id: &str = field(card, "id")?;
                match field::<&str>(card, "kind")? {
                    "item" if game.gd.item(id).is_some() => {}
                    name @ ("bounty" | "tactic") => {
                        let row = game.gd.choices()["cards"][name]
                            .as_array()
                            .and_then(|cards| cards.iter().find(|c| c["effectId"] == id))
                            .ok_or("invalid draft card")?;
                        if name == "tactic" {
                            card["team"] = json!(row["team"] == true);
                        }
                    }
                    _ => return Err("invalid draft card".into()),
                }
                if card.get("idx").is_some_and(|v| v != i) {
                    return Err("invalid draft card index".into());
                }
                card["idx"] = i.into();
            }
            let mut taken = Map::new();
            for i in field::<Vec<usize>>(choice, "taken")? {
                if i >= cards.len() || taken.insert(i.to_string(), json!(true)).is_some() {
                    return Err("invalid taken card".into());
                }
            }
            if taken.len() != idx {
                return Err("taken cards do not match preceding seats".into());
            }
            let family: &str = field(choice, "family")?;
            game.state.sp = json!({"order":order,"idx":idx,"picks":{},"taken":taken,"family":family,"cards":cards});
            Phase::SpDraft
        }
        Prep => {
            if matches!(name, "personal" | "command") {
                let id: &str = field(choice, "id")?;
                let mut cards: Vec<Value> = field(choice, "cards")?;
                if id.trim().is_empty() {
                    return Err("missing choice ID".into());
                }
                if name == "personal" {
                    for card in &mut cards {
                        card["effectId"] = json!(field::<&str>(card, "id")?);
                    }
                    game.players[seat].personal_choice =
                        json!({"id":id,"round":game.state.round,"cards":cards});
                } else {
                    let ids = cards
                        .iter()
                        .map(|c| field::<&str>(c, "effectId"))
                        .collect::<Result<Vec<_>, _>>()?;
                    let drafts = &mut game.players[seat].command_drafts;
                    let page = json!({"id":id,"cards":ids});
                    if drafts.is_empty() {
                        drafts.push(page)
                    } else {
                        drafts[0] = page;
                    }
                }
            }
            Phase::Prep
        }
    };
    Ok(kind)
}

/// A seat that already picked is null when the view no longer tells who went when. What it took still counts.
fn order<'a>(
    game: &'a Match,
    seat: usize,
    choice: &Value,
) -> Result<(Vec<Option<&'a str>>, usize), String> {
    let seats: Vec<Option<usize>> = field(choice, "order")?;
    let idx = field::<usize>(choice, "idx")?;
    let mut known = BTreeSet::new();
    if seats.get(idx) != Some(&Some(seat))
        || seats.len() > game.players.len()
        || seats[idx..].contains(&None)
        || !seats.iter().flatten().all(|i| known.insert(i))
    {
        return Err("wrong turn, repeated or missing seat in draft".into());
    }
    let ids = seats
        .iter()
        .map(|i| {
            i.map(|i| {
                game.players
                    .get(i)
                    .map(|p| p.player_id.as_str())
                    .ok_or("unknown draft seat")
            })
            .transpose()
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((ids, idx))
}

pub fn diy_slots(choice: &Value) -> Result<Value, String> {
    let mut picks = Map::new();
    for slot in crate::rows(choice, "slots")? {
        let id: String = field(slot, "id")?;
        if !slot["pick"].is_object() || picks.insert(id, slot["pick"].clone()).is_some() {
            return Err("missing pick or duplicate DIY slot".into());
        }
    }
    Ok(Value::Object(picks))
}
