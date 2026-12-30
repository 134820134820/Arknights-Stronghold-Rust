//! Follow a match that is played elsewhere. An outside program reports what one seat can see; this crate rebuilds that
//! seat with the ordinary match rules and answers with the decision, the legal actions and the moves of a layout.
//!
//! [Port::request] takes one JSON request and returns its data. A failed request, `waiting` and `conflict` leave the
//! match as it was.
//!
//! | `op` | Fields | Reply |
//! | --- | --- | --- |
//! | `open` | `directory` (absolute), `clock` (`"device"`) | `version`, `clock`, and the pace of ordinary (`combat`) and leader battles |
//! | `live_view` | `game_id`, `mode`, `seats`, `seat`, `view`, optional `account`, `confirm`, `verified` | the decision, see below |
//! | `live_project` | `game_id`, `seat`, `decision_id`, `action` | `expected` observation, `checks` (paths that show the action worked), `readback` (paths only the next view can tell). An `end` adds `replay`, the seat's whole position before the battle. Its `wave` uses the visible preview when bounties are known. `carry` holds the remaining seat state. Its `unread` holds `activeTactics` when a teammate may have taken a team tactic unseen |
//! | `live_plan` | `game_id`, `seat`, `decision_id`, one of `layout` and `action`, optional `unsupported: ["turn"]` | `steps`, empty when the board matches |
//! | `live_battle` | `game_id`, `seat`, `round`, `result`, `victory` for a leader battle | `issues`, `unknown` |
//! | `live_export` / `live_import` | `game_id`, `snapshot` | the followed match as text, and back. Decision IDs from before an import are void |
//! | `enemy_traits` | `mode` | what every enemy of the mode is and does, see below |
//! | `wave_sites` | `mode` | where flying enemies pass and leaders' parts and summons appear, see below |
//! | `live_detail` | `mode`, base `id`, `level`, optional `tier` | the form of the operator: `id`, `tier`, `golden` |
//!
//! # Views
//!
//! Each view describes the full screen. A field that could not be read is left out or `null`, while an empty list
//! means it was read and is empty. What the views cannot tell comes back as `null` with its path in `unknown`. A
//! match may be joined in any round.
//!
//! Preparation: `round`, `map` and `self` with
//! - `lp`, `funds`, `strategy`. In co-op leader rounds, report shared life in `lp`. The observation exposes it as `teamLp` and leaves unknown personal life null.
//! - `hand` and `temp`, one entry or `null` per slot, and `board`, whose pieces add `row`, `col`, `dir`. A piece is
//!   `{uid, kind, id}` with `kind` `chess`, `item` or `token`. The caller picks `uid` and keeps it all match. An
//!   operator lists its equipment in `items`, `[]` for none; a summon names its `owner` and `count`, or leaves `owner` out when two operators could own it;
//! - `shop`: `level`, `slots` of `{kind, id, price}`, `frozen`, `freeRefreshes`, `refreshPrice`, `upgradePrice`, and
//!   `offer: {slots}` when a reward takes the place of the goods. The shop's own `slots` are then empty, `frozen`,
//!   `freeRefreshes` and `refreshPrice` may be `null`, and `upgradePrice` still counts: a pending reward only stops
//!   buying, refreshing and freezing;
//! - optional `bonds: [{bondId, layers}]`, `command` (`effectId`, `lit`, `currentCost`, `cooldown`, `usesLeft`),
//!   `deployCap` or `slotsLeft`, `deployMap`, `canArrange`, `overflowWarning`, and `deployField` (`bossL` or `bossR`),
//!   which leader rounds require.
//!
//! Optional next to `self`: `boss`, `factions`, `disabledBonds`, `activeBounties: [{id, roundsLeft}]`, `bountyKeys`
//! (the possible enemy types of each listed bounty), `commandMarks`, `allies: [{seat, alive, lp}]`, and either
//! `nextEnemies` or `enemyKinds`, every ordinary enemy type shown for the round. Types that fit exactly one wave are completed to
//! its preview (`previewSource` is then `uniqueKinds`, otherwise `unresolved`). A co-op leader field is previewed
//! whole, both halves of it, whether two seats share it or one has it alone.
//!
//! Choice pages go into `choice`:
//! - round 0: `{kind:"bond", groups}`, `{kind:"info"}`, `{kind:"band", order, idx, skipsLeft, picks:[{seat, strategy}],
//!   available?}`, `{kind:"diy", slots:[{id, pick}]}`;
//! - later: `{kind:"card", family, order, idx, cards:[{kind, id}], taken}`. `order` lists seats, `idx` is the turn and
//!   the picks before it have to be complete. In both drafts a seat of `order` that already picked may be `null` when
//!   who went first is unknown;
//! - over the preparation: `{kind:"personal", id, cards:[{id, enemyKey}]}` and `{kind:"command", id,
//!   cards:[{effectId}]}`. `self` may be left out while such a page covers a match already followed.
//!
//! # Confirming an action
//!
//! `confirm: {decision_id, action}` with the next view gives `status`:
//! - `confirmed`, together with the next decision;
//! - `waiting`: the view does not show the action yet. Look at `paths` and ask again;
//! - `conflict`: `issues` lists what was `predicted` and `seen`. List a path in `verified` to accept what was seen.
//!
//! `["end"]` is confirmed by `view: {round, battle: true}`. Then report the battle once: `result.leaks` counts the
//! leaked enemies, before teammates help, or is `null` when unknown. Without `result.layerGains`, the layers of every
//! active bond stay unknown until a view shows them. Rewards that a bond pays per layer step count as paid up to the
//! layers in view. `result.totals` may hold the enemy totals shown.
//! Without a view of the start, as when a countdown ends the preparation, report the battle right away.
//!
//! # What enemies do
//!
//! `enemy_traits` depends on nothing but the mode and is the same on every call. `mode` is any mode of the season.
//!
//! - `vocabulary`: every closed list of the table, in a fixed order. `traits` explains each tag (`name`, `meaning`,
//!   `values` with their units); the others are `elements`, `immunities`, `ranks`, `attacks` and `damage`.
//! - `enemies`: one row per enemy key. `hp`, `atk`, `def`, `res`, `attack_interval` (seconds), `attack_speed` (100 is
//!   normal), `move_speed`, `range` (tiles; 0 is melee, 99 the whole field), `weight`, `block`, `life_cost`,
//!   `element_resistance` and `element_reduction` are its numbers; `name`, `rank`, `attack`, `damage`, `elements`,
//!   `immune`, `flying`, `counted` (among the wave's total) and `friendly` (on the player’s side) say what it is;
//!   `summons` names the enemies it brings, and `traits` holds its tags as `{tag: {value: number}}`.
//! - `round_scale`: per round `hpMul`, `atkMul`, `speedMul` and, where they apply, `aspdAdd` and `supplyHpMul`. The
//!   rows are not scaled yet. A leader's HP is final; an enemy tagged `hit_counted` has its scaled HP divided by
//!   `supplyHpMul`.
//! - `leaders`: per leader its `enemy`, whether it is `hidden`, its `parts`, and in `changed` the whole rows of other
//!   enemies whose numbers differ in its battle.
//!
//! # Where they come
//!
//! `wave_sites` is just as fixed. Tiles are `[row, col]` of `observation.self.deployMap`. Leader fields are given for
//! the left seat; the right seat reads `20 - col`. `paired` is `true` when two co-op seats share the leader's field,
//! `false` for one alone, and `null` in every other round.
//!
//! - `flights`: one row per way to fly, for a `round` (and `leader`). `cells` are the tiles passed in order; at each
//!   index in `jumps` the enemy reappears there, at once or about 3 s after leaving the field. `source` is `wave` or
//!   `summon`, `gate` `upper` or `lower`, and `bounty` tells whether flying bounties take it too. `groups` lists who comes
//!   (`{time, slot, enemy}`): a fixed `enemy` comes in every match, a `slot` only when the round has drawn a flying
//!   enemy for it.
//! - `parts` and `summons`: per leader, rows of `enemy`, `cells` (empty with `fixed: false`, when the place depends on
//!   the operators), `trigger` (`start`, `timer`, `leader_hp` with its `hp_ratio`, `skill`), the first `time`, the
//!   period `every`, and `count`; `null` where nothing is known beforehand.
//!
//! Both replies carry a `table_digest` (SHA-256 of their content), and `enemy_traits` also a `vocabulary_digest`, so
//! that a program can tell whether a table it has kept is still the same.
mod choice;
mod enemy_traits;
mod gear;
mod ledger;
mod pieces;
mod port;
mod projection;
mod replay;
mod seat;
mod wave_sites;

#[cfg(test)]
mod tests;

pub use port::Port;

use serde::Deserialize;
use serde_json::{Value, json};
use simcore_match::{
    decision,
    flow::phases::DecisionKind,
    match_state::{Match, MatchOptions},
    player_state::Seat,
};
use simcore_season::Season;

#[derive(Deserialize)]
#[serde(tag = "op", deny_unknown_fields)]
enum Request {
    #[serde(rename = "live_project")]
    Project {
        game_id: String,
        seat: usize,
        decision_id: u64,
        action: Value,
    },
    #[serde(rename = "live_battle")]
    Battle {
        game_id: String,
        seat: usize,
        round: i32,
        result: Value,
        victory: Option<bool>,
    },
    #[serde(rename = "live_export")]
    Export { game_id: String },
    #[serde(rename = "live_import")]
    Import { game_id: String, snapshot: String },
    #[serde(rename = "live_detail")]
    Detail {
        mode: String,
        id: String,
        tier: Option<i32>,
        level: i32,
    },
    #[serde(rename = "live_view")]
    View {
        confirm: Option<Confirmation>,
        #[serde(default)]
        verified: Vec<String>,
        game_id: String,
        mode: String,
        seats: usize,
        seat: usize,
        view: Value,
        account: Option<Value>,
    },
    #[serde(rename = "live_plan")]
    Plan {
        #[serde(default)]
        unsupported: Vec<String>,
        game_id: String,
        decision_id: u64,
        seat: usize,
        #[serde(default, deserialize_with = "present")]
        layout: Option<Value>,
        #[serde(default, deserialize_with = "present")]
        action: Option<Value>,
    },
}

fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirmation {
    decision_id: u64,
    action: Value,
}

struct Reading {
    game_id: String,
    seat: usize,
    game: Match,
    kind: DecisionKind,
    frame: Value,
    // No page since the battle has shown the layers of any bond.
    bonds_unread: bool,
}

/// One seat of one match, advanced only by confirmed actions and reported battles.
#[derive(Default)]
struct Live {
    book: Option<ledger::Book>,
    current: Option<Reading>,
    id: u64,
}

fn project_preview(target: &mut Value, preview: Option<Vec<Value>>) {
    target["previewSource"] = json!(if preview.is_some() {
        "uniqueKinds"
    } else {
        "unresolved"
    });
    target["nextEnemies"] = preview.map_or(Value::Null, Value::Array);
}

impl Live {
    fn reading(&self, id: &str, seat: usize, n: u64) -> Result<&Reading, String> {
        self.current
            .as_ref()
            .filter(|r| r.game_id == id && r.seat == seat && n == self.id)
            .ok_or_else(|| "unknown game, seat or stale decision".into())
    }

    fn request(&mut self, season: &Season, request: &Value) -> Result<Value, String> {
        match Request::deserialize(request).map_err(|e| e.to_string())? {
            Request::Export { game_id } => {
                let book = self
                    .book
                    .as_ref()
                    .filter(|b| b.game_id == game_id)
                    .ok_or("unknown game")?;
                Ok(json!({"snapshot":serde_json::to_string(book).map_err(|e|e.to_string())?}))
            }
            Request::Import { game_id, snapshot } => {
                self.book = Some(ledger::Book::restore(&snapshot, &game_id, season)?);
                self.current = None;
                Ok(json!({}))
            }
            Request::Detail {
                mode,
                id,
                tier,
                level,
            } => {
                let gd = season.modes.get(&mode)?;
                let base = gd.chess(&id).ok_or("unknown chess")?;
                let id = base["baseId"].as_str().unwrap_or(&id);
                let rec = std::iter::once(id)
                    .chain(gd.golden_id_of(id).as_deref())
                    .filter_map(|id| gd.chess(id))
                    .find(|r| r["status"]["level"] == level && tier.is_none_or(|n| r["tier"] == n))
                    .ok_or("no form of this operator has that tier and level")?;
                Ok(json!({"id":rec["chessId"],"tier":rec["tier"],"golden":rec["isGolden"]}))
            }
            Request::Project {
                game_id,
                seat,
                decision_id,
                action,
            } => self.reading(&game_id, seat, decision_id)?.project(&action),
            Request::Battle {
                game_id,
                seat,
                round,
                result,
                victory,
            } => {
                let mut book = self
                    .book
                    .clone()
                    .filter(|b| b.game_id == game_id && b.seat == seat)
                    .ok_or("unknown game or seat")?;
                if !book.player.ready && !book.settled && book.prepared && book.round == round {
                    book.finish(season)?;
                }
                let mut issues = Vec::new();
                if let Some(totals) = result["totals"].as_array()
                    && totals.iter().any(|v| !book.explains_total(v))
                {
                    issues.push("enemyTotal");
                }
                book.battle(season, round, result, victory)?;
                let unknown = json!(book.unknown);
                self.book = Some(book);
                self.current = None;
                Ok(json!({"issues":issues,"unknown":unknown}))
            }
            Request::View {
                confirm,
                verified,
                game_id,
                mode,
                seats,
                seat,
                mut view,
                account,
            } => {
                if game_id.trim().is_empty() {
                    return Err("missing game_id".into());
                }
                let confirmed = confirm.is_some();
                let mut prior = self.book.clone().filter(|b| b.game_id == game_id);
                if let Some(b) = &prior
                    && (b.mode != mode || b.seats != seats || b.seat != seat)
                {
                    return Err("wrong game mode or seat".into());
                }
                let round = view["round"].as_i64().and_then(|n| n.try_into().ok());
                if round.is_some_and(|n| season.modes.get(&mode).is_ok_and(|gd| gd.is_leader_round(n))) {
                    seat::name_team_life(&mut view);
                }
                if let Some(shop) = view.pointer_mut("/self/shop") {
                    seat::spell_out_freeze(shop, prior.as_ref().map(|b| &b.player));
                }
                if let Some(c) = confirm {
                    let current = self.reading(&game_id, seat, c.decision_id)?;
                    let b = match current.confirm(
                        &c.action,
                        &view,
                        prior.as_ref().ok_or("missing book")?,
                        &verified,
                    )? {
                        Ok(b) => b,
                        Err(response) => return Ok(response),
                    };
                    if c.action[0] == "end" {
                        self.book = Some(b);
                        self.current = None;
                        return Ok(json!({"status":"confirmed","battle":true}));
                    }
                    prior = Some(b);
                } else if let Some(old) = &prior
                    && !old.visible.is_null()
                    && view["round"] == old.round
                {
                    let ignore = old.unknown.union(&old.unread).cloned().collect();
                    let bad = projection::compare(&old.visible, &view, &ignore);
                    if bad
                        .iter()
                        .any(|x| !verified.iter().any(|p| x["path"] == *p))
                    {
                        return Ok(projection::reject("conflict", bad));
                    }
                }
                let result = ledger::read_view(
                    season,
                    prior.as_ref(),
                    &game_id,
                    &mode,
                    seats,
                    seat,
                    view,
                    account,
                );
                if !confirmed && result.is_err() {
                    self.current = None;
                }
                let (book, reading, mut frame) = result?;
                let corrections = frame["corrections"].as_array().unwrap();
                if corrections.iter().any(|x| {
                    x["path"] == "/bountyKeys" || !verified.iter().any(|p| x["path"] == *p)
                }) {
                    return Ok(projection::reject("conflict", corrections.clone()));
                }
                let game = &reading.game;
                let kind = reading.kind;
                frame["verified"] = json!(verified);
                frame["status"] = json!(if confirmed { "confirmed" } else { "read" });
                self.book = Some(book);
                self.id = self.id.checked_add(1).ok_or("decision IDs exhausted")?;
                frame["slot"] = json!(0);
                frame["game_id"] = json!(game_id);
                frame["seat"] = json!(seat);
                frame["round"] = json!(game.state.round);
                frame["phase"] = json!(kind.as_str());
                frame["decision_id"] = json!(self.id);
                self.current = Some(reading);
                Ok(frame)
            }
            Request::Plan {
                game_id,
                decision_id,
                seat,
                layout,
                unsupported,
                action,
            } => {
                let reading = self.current.as_ref().ok_or("live_view required")?;
                if decision_id != self.id || game_id != reading.game_id || seat != reading.seat {
                    return Err("wrong game_id, seat or stale decision_id".into());
                }
                if reading.frame["observation"]["self"]["canArrange"] != true {
                    return Err("a layout needs preparation without an open page".into());
                }
                let steps = match (layout, action) {
                    (Some(target), None) => reading.game.plan_layout(seat, &target)?,
                    (None, Some(action)) => vec![reading.game.plan_move(seat, &action)?],
                    _ => return Err("provide one move or a layout".into()),
                };
                Ok(json!({"steps":reading.moves(steps,&unsupported)?}))
            }
        }
    }
}

fn observed_game(
    season: &Season,
    mode: &str,
    seats: usize,
    seat: usize,
    view: &Value,
    account: Option<Value>,
) -> Result<Match, String> {
    let gd = season.modes.get(mode)?;
    if !(1..=4).contains(&seats)
        || seat >= seats
        || (gd.is_solo() && seats != 1)
        || (!gd.is_solo() && !mode.starts_with("mode_multi_"))
    {
        return Err("invalid mode or seats".into());
    }
    if view.get("modeId").is_some_and(|v| v != mode)
        || view.get("seatCount").is_some_and(|n| n != seats)
        || view["self"].get("seat").is_some_and(|n| n != seat)
    {
        return Err("view belongs to a different mode or seat".into());
    }
    let round: i32 = field(view, "round")?;
    if round < 0 || round > gd.last_round() && gd.hidden_round() != Some(round) {
        return Err("invalid round".into());
    }
    let map = match view.get("map") {
        None | Some(Value::Null) if round == 0 => None,
        Some(Value::String(id))
            if gd.stage(id).is_some()
                && gd.mode()["stages"]
                    .as_array()
                    .is_some_and(|stages| stages.iter().any(|s| s == id)) =>
        {
            Some(id.clone())
        }
        _ => return Err("unknown or unavailable map for this mode".into()),
    };
    let mut account = account.unwrap_or_else(|| json!({}));
    if !account.is_object() {
        return Err("account must be an object".into());
    }
    if view["choice"]["kind"] == "diy" {
        account["diy"] = choice::diy_slots(&view["choice"])?;
    }
    let empty = json!({});
    let players = (0..seats)
        .map(|i| Seat::from_account(i, if i == seat { &account } else { &empty }))
        .collect::<Result<Vec<_>, _>>()?;
    // Only the tables and seats of this new match are used. Its random opening is replaced by what is read.
    let mut game = Match::new(gd, MatchOptions { seed: 1 }, players)?;
    game.wave_setup = Value::Null.into();
    game.state.round = round;
    game.state.stage_id = map;
    game.state.bond_choice = None;
    game.state.boss_id = None;
    game.state.hidden_boss_id = None;
    game.state.factions.clear();
    let off: Vec<String> = field::<Option<Vec<String>>>(view, "disabledBonds")?.unwrap_or_default();
    if off.iter().any(|id| game.gd.bond(id).is_none()) {
        return Err("unknown disabled bond".into());
    }
    if round > 0
        && let Some(visible) = field::<Option<Vec<String>>>(&view["self"], "diyBring")?
    {
        let ps = &mut game.players[seat];
        let mut seen = std::collections::BTreeSet::new();
        if visible
            .iter()
            .any(|id| !ps.diy.contains_key(id) || !seen.insert(id))
        {
            return Err("unconfigured or repeated DIY bring slot".into());
        }
        ps.diy_bring = Some(visible);
    }
    game.set_disabled_bonds(off);
    if !view["commandMarks"].is_null() {
        for mark in rows(view, "commandMarks")? {
            if !mark.is_object() {
                return Err("invalid command mark".into());
            }
            let mut mark = mark.clone();
            mark.as_object_mut().unwrap().remove("id");
            mark["round"] = json!(round);
            game.players[seat].command_marks.push(mark);
        }
    }
    Ok(game)
}

// Teammates, enemy preview and shop come from the view.
fn project_visible(
    frame: &mut Value,
    view: &Value,
    allies: Value,
    kind: DecisionKind,
    complete: bool,
) -> Result<(), String> {
    let output = &mut frame["observation"];
    for key in ["boss", "factions", "nextEnemies"] {
        output[key] = view[key].clone();
    }
    output["allies"] = allies;
    if kind == DecisionKind::DiyBring
        && rows(&view["choice"], "slots")?.len() != rows(&output["choice"], "slots")?.len()
    {
        return Err("unavailable DIY option in the view".into());
    }
    if view["disabledBonds"].is_null() {
        output["disabledBonds"] = Value::Null;
    }
    if kind == DecisionKind::Prep {
        seat::visible_actions(frame, &view["self"], complete);
    }
    if kind == DecisionKind::Band && view["choice"].get("available").is_some() {
        // A currently disabled strategy can still be in the season's catalog.
        let ids = field::<Vec<String>>(&view["choice"], "available")?;
        let visible = ids.iter().collect::<std::collections::BTreeSet<_>>();
        let actions = frame["legal"]
            .as_array_mut()
            .ok_or("missing strategy menu")?;
        if visible.len() != ids.len()
            || ids
                .iter()
                .any(|id| !actions.contains(&json!(["pickBand", id])))
        {
            return Err("invalid, repeated or unavailable strategy".into());
        }
        actions.retain(|a| a[0] != "pickBand" || ids.iter().any(|id| a[1] == *id));
    }
    if rows(frame, "legal")?.is_empty() {
        return Err("no executable action for the visible controls".into());
    }
    Ok(())
}

// A command on the teammate with the fewest life points needs all of them. With a partial panel it has no target,
// while the observation still shows the panel as it was read.
fn install_ally_health(game: &mut Match, seat: usize, panel: &Value) -> bool {
    let rows = panel.as_array().map(Vec::as_slice).unwrap_or_default();
    let complete = rows.len() + 1 == game.players.len()
        && rows.iter().all(|row| {
            matches!((row["alive"].as_bool(), row["lp"].as_f64()),
            (Some(alive), Some(lp)) if lp >= 0. && alive == (lp > 0.))
        });
    for (i, p) in game.players.iter_mut().enumerate() {
        if i == seat {
            continue;
        }
        let row = rows.iter().find(|v| v["seat"] == i);
        p.alive = complete && row.is_some_and(|r| r["alive"] == true);
        if let Some(lp) = row.and_then(|r| r["lp"].as_f64()).filter(|&n| n >= 0.) {
            p.lp = lp;
        }
    }
    complete
}

fn visible_allies(panel: &Value, seat: usize, seats: usize) -> Result<Value, String> {
    if panel.is_null() {
        return Ok(Value::Null);
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut allies = Vec::new();
    for row in panel.as_array().ok_or("invalid ally panel")? {
        let id: usize = field(row, "seat")?;
        if id == seat || id >= seats || !seen.insert(id) {
            return Err("invalid or repeated ally seat".into());
        }
        allies.push(json!({"seat":id, "lp":row["lp"],"alive":row["alive"],
            "strategy":row["strategy"], "shopLevel":row["shopLevel"],
            "boardCount":row["boardCount"], "bonds":row["bonds"]}));
    }
    Ok(Value::Array(allies))
}

fn field<'a, T: Deserialize<'a>>(source: &'a Value, key: &str) -> Result<T, String> {
    T::deserialize(&source[key]).map_err(|e| format!("invalid {key}: {e}"))
}

fn rows<'a>(source: &'a Value, key: &str) -> Result<&'a [Value], String> {
    source[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("expected {key} to be an array"))
}
