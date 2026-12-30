use super::*;
use simcore_match::{bonds_meta::compute_bonds, player_state::PlayerState};
use simcore_match::{flow::phases::Flow, match_state::MatchRng, player::layout_moves::MoveStep};
use std::collections::BTreeSet;

struct Projection {
    game: Match,
    expected: Value,
    random: BTreeSet<String>,
    checks: Vec<String>,
    uncertain_layers: BTreeSet<String>,
    unseen: BTreeSet<usize>,
    hidden: BTreeSet<String>,
    // The action drew from any random stream.
    rolled: bool,
}

const ROLL_SAMPLES: u32 = 16;
// Rolls tried until a wanted piece comes. The rule can draw something else first, such as the bond it is from.
const DRAW_SAMPLES: u32 = 6;
const MATCH_SAMPLES: u32 = 160;

/// Sample possible outcomes, including draws that can trigger merges or special effects.
pub(super) fn rolls(
    base: &Match,
    seat: usize,
    play: impl Fn(Match) -> Result<Match, String>,
) -> Result<Vec<Match>, String> {
    let roll = |seed, wanted| {
        let mut start = base.clone();
        if let Some(ids) = wanted {
            start.probe_candidates(ids);
        }
        probe_roll(start, seed, &play)
    };
    let mut out = vec![roll(1, None)?];
    let (now, start) = (&out[0].rng, MatchRng::new(1));
    let drawn = now.meta.0 != start.meta.0 || now.draft.0 != start.draft.0 || now.setup.0 != start.setup.0;
    for seed in 2..=if drawn { ROLL_SAMPLES } else { 3 } {
        out.push(roll(seed, None)?);
    }
    if drawn {
        for seed in 1..=ROLL_SAMPLES / 2 {
            out.push(roll(seed, Some(BTreeSet::new()))?);
        }
        let old: BTreeSet<_> = base.players[seat].all_chess().iter().map(|p| p.uid).collect();
        let gained = |game: &Match| game.players[seat].all_chess().iter().filter(|p| !old.contains(&p.uid)).count();
        let operators = out.iter().map(gained).max().unwrap_or(0);
        let mut eventful = base.eventful_draws(seat, operators);
        eventful.extend(out[0].eventful_draws(seat, operators));
        let gear: Vec<_> = eventful.iter().filter(|id| base.gd.item(id).is_some()).cloned().collect();
        for id in eventful {
            let wanted = BTreeSet::from([id.clone()]);
            for seed in 1..=DRAW_SAMPLES {
                let game = roll(seed, Some(wanted.clone()))?;
                let parts = game.new_parts(seat, base);
                out.push(game);
                if !parts.contains(&id) {
                    continue;
                }
                if base.gd.item(&id).is_none() {
                    for item in &gear {
                        if !parts.contains(item) {
                            out.push(roll(seed, Some(BTreeSet::from([id.clone(), item.clone()])))?);
                        }
                    }
                }
                break;
            }
        }
    }
    Ok(out)
}

fn matching(
    seat: usize,
    hidden_varies: bool,
    sample: impl Fn(u32) -> Result<Option<Match>, String>,
    reproduces: impl Fn(&Value) -> bool,
    misses: &mut Vec<Value>,
) -> Result<Option<(Match, Value, BTreeSet<String>)>, String> {
    let mut found: Option<(Value, Match, Value)> = None;
    let mut ambiguous = BTreeSet::new();
    for seed in 1..=MATCH_SAMPLES {
        if found.is_some() && (!hidden_varies || seed > ROLL_SAMPLES) {
            break;
        }
        let Some(game) = sample(seed)? else {
            continue;
        };
        let frame = decision::after_action(&game, seat)?;
        if !reproduces(&frame) {
            misses.push(frame);
            continue;
        }
        let print = hidden(&game.players[seat]);
        if let Some((first, _, _)) = &found {
            varied(first, &print, "/hidden", &mut ambiguous);
        } else {
            found = Some((print, game, frame));
        }
    }
    if found.is_some() {
        misses.clear();
    }
    Ok(found.map(|(_, game, frame)| (game, frame, ambiguous)))
}

pub(super) fn rest_context(mut open: BTreeSet<String>) -> BTreeSet<String> {
    open.extend(["/self/shop/slots", "/self/shop/offer", "/self/command/usable"].map(String::from));
    open
}

pub(super) fn match_rest(
    seat: usize,
    hidden_varies: bool,
    sample: impl Fn(u32) -> Result<Option<Match>, String>,
    view: &Value,
    mut open: BTreeSet<String>,
    rolls: &mut Vec<Value>,
) -> Result<Option<(Match, Value, BTreeSet<String>)>, String> {
    for area in gear::AREAS {
        open.remove(area);
    }
    matching(seat, hidden_varies, sample, |frame| compare(frame, view, &open).is_empty(), rolls)
}

fn probe_roll(
    mut base: Match,
    seed: u32,
    play: impl Fn(Match) -> Result<Match, String>,
) -> Result<Match, String> {
    base.rng = MatchRng::new(seed);
    let mut game = play(base)?;
    game.probe_draws(None);
    Ok(game)
}

pub(super) fn roll_toward(
    mut base: Match,
    seed: u32,
    arrivals: &BTreeSet<String>,
    play: impl Fn(Match) -> Result<Match, String>,
) -> Result<Match, String> {
    base.probe_draws(seed.is_multiple_of(2).then(|| arrivals.clone()));
    probe_roll(base, seed, play)
}

// Recover hidden state from a sample consistent with the observed transition.
pub(super) fn hidden(ps: &PlayerState) -> Value {
    let mut ps = ps.clone();
    ps.lp = 0.;
    ps.funds = 0.;
    ps.pending_funds = 0.;
    ps.band_id = None;
    ps.layers.clear();
    ps.bonds = Default::default();
    ps.shop.level = 0;
    ps.shop.upgrade_price = Value::Null;
    ps.shop.slots.clear();
    ps.shop.frozen = false;
    ps.shop.free_refreshes = 0;
    ps.offers.clear();
    ps.hand.clear();
    ps.board.clear();
    ps.temp.clear();
    ps.temp_due.clear();
    ps.stats.clear();
    ps.last_result = Value::Null;
    // A shown choice page replaces its first draft.
    ps.personal_choice = Value::Null;
    if let Some(page) = ps.command_drafts.first_mut() {
        *page = Value::Null;
    }
    serde_json::to_value(ps).unwrap_or_default()
}

const VISIBLE: &[&str] = &[
    "/teamLp",
    "/self/lp",
    "/self/funds",
    "/self/strategy",
    "/self/board",
    "/self/temp",
    "/self/hand",
    "/self/bonds",
    "/self/deployCap",
    "/self/shop/level",
    "/self/shop/frozen",
    "/self/shop/freeRefreshes",
    "/self/shop/refreshPrice",
    "/self/shop/upgradePrice",
    "/self/shop/slots",
    "/self/shop/offer",
    "/choice",
    "/self/command/usable",
    "/self/command/usesLeft",
    "/self/command/currentCost",
    "/self/command/cooldown",
    "/self/command/effectId",
    "/activeBounties",
    "/commandMarks",
];
fn eq(a: &Value, b: &Value) -> bool {
    a == b || (a.is_number() && a.as_f64() == b.as_f64())
}
fn slots(page: &Value) -> Value {
    page.as_array()
        .into_iter()
        .flatten()
        .map(|s| {
            if s.is_null() || s["sold"] == true {
                Value::Null
            } else {
                json!([s["kind"], s["id"], s["price"].as_f64(), s["frozen"] == true])
            }
        })
        .collect()
}
// Allow a new vacancy at the left edge when the rest of the stock shifts as a group.
fn left_vacancy(old: &Value, predicted: &Value, seen: &Value) -> bool {
    let (Some(old), Some(want), Some(got)) =
        (old.as_array(), predicted.as_array(), seen.as_array())
    else {
        return false;
    };
    let n = old.len();
    n > 0
        && want.len() == n + 1
        && got.len() == n + 1
        && want[n - 1].is_null()
        && got[0].is_null()
        && want[..n - 1] == got[1..n]
        && want[n] == got[n]
}

#[test]
fn shop_expansion_preserves_every_existing_slot() {
    let old = json!([1, null, 2, 3]);
    let want = json!([1, null, 2, null, 3]);
    assert!(left_vacancy(&old, &want, &json!([null, 1, null, 2, 3])));
    for got in [
        json!([null, 1, 2, null, 3]),
        json!([null, 1, null, 4, 3]),
        json!([null, 1, null, 2, 4]),
        json!([null, 1, null, 2]),
    ] {
        assert!(!left_vacancy(&old, &want, &got));
    }
    assert!(!left_vacancy(&want, &want, &json!([null, 1, null, 2, 3])));
}

// Keep the expiry and position of a hidden draw. Its identity stays unknown.
fn forget_unseen(game: &mut Match, seat: usize, unseen: &BTreeSet<usize>) {
    for &i in unseen {
        if let Some(Some(piece)) = game.players[seat].temp.get_mut(i) {
            piece.id.clear();
        }
    }
}

pub(super) fn fact(v: &Value, path: &str) -> Value {
    let raw = v.pointer(path).unwrap_or(&Value::Null);
    match path {
        "/self/temp" | "/self/hand" | "/self/board" => json!(inventory(v, path)),
        "/self/shop/slots" => slots(raw),
        "/self/shop/offer" if !raw.is_null() => slots(&raw["slots"]),
        "/self/bonds" => raw
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| {
                Some((
                    b["bondId"].as_str()?.to_owned(),
                    json!(b["layers"].as_f64()),
                ))
            })
            .collect(),
        "/activeBounties" => raw
            .as_array()
            .map(|rows| {
                Value::Array(
                    rows.iter()
                        .map(|b| json!([b["id"], b["roundsLeft"].as_f64()]))
                        .collect(),
                )
            })
            .unwrap_or(Value::Null),
        "/choice" => raw["kind"].clone(),
        "/commandMarks" => {
            let mut marks = raw.clone();
            for mark in marks.as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
                mark.shift_remove("itemId");
            }
            marks
        }
        _ => raw.clone(),
    }
}
// Bond rows are keyed by ID and may disappear while dormant. A changed
// lineup alone does not invalidate every layer balance.
pub(super) fn varied_layers(game: &Match, alt: &Match, seat: usize, out: &mut BTreeSet<String>) {
    let a = &game.players[seat].layers;
    let b = &alt.players[seat].layers;
    for id in a.keys().chain(b.keys()) {
        if a.get(id).copied().unwrap_or_default() != b.get(id).copied().unwrap_or_default() {
            out.insert(format!("/self/bonds/{id}"));
        }
    }
}

pub(super) fn open_layers(base: &Match, game: &Match, alts: &[Match], seat: usize) -> BTreeSet<String> {
    let mut open = BTreeSet::new();
    for alt in alts {
        varied_layers(game, alt, seat, &mut open);
    }
    if !open.is_empty() {
        open.extend(active_layers(base, seat));
        open.extend(active_layers(game, seat));
    }
    open
}

fn active_layers(game: &Match, seat: usize) -> impl Iterator<Item = String> {
    let bonds = game.players[seat].bonds.iter();
    bonds.filter(|(id, bond)| bond.active && !game.gd.no_stack(id)).map(|(id, _)| format!("/self/bonds/{id}"))
}

// A hidden chess gain can increase the incoming unit's bonds, including
// bonds absent from the current lineup and from a finite set of rolls.
pub(super) fn unread_gain_layers(game: &Match, out: &mut BTreeSet<String>) {
    for id in &game.gd.bond_ids {
        if !game.gd.no_stack(id) && game.bond_live(id) {
            out.insert(format!("/self/bonds/{id}"));
        }
    }
}

pub(super) fn mask(view: &mut Value, path: &str) {
    if let Some(id) = path.strip_prefix("/self/bonds/") {
        if let Some(row) = view["self"]["bonds"]
            .as_array_mut()
            .and_then(|bs| bs.iter_mut().find(|b| b["bondId"] == id))
        {
            row["layers"] = Value::Null;
        }
    } else if let Some(v) = view.pointer_mut(path) {
        *v = Value::Null;
    }
}

pub(super) fn varied(a: &Value, b: &Value, path: &str, out: &mut BTreeSet<String>) {
    if eq(a, b) {
        return;
    }
    if let (Some(x), Some(y)) = (a.as_object(), b.as_object()) {
        for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
            varied(&a[k], &b[k], &format!("{path}/{k}"), out);
        }
    } else {
        out.insert(path.into());
    }
}
pub(super) fn overlaps(set: &BTreeSet<String>, path: &str) -> bool {
    set.iter().any(|p| {
        p == path
            || path.strip_prefix(p).is_some_and(|r| r.starts_with('/'))
            || p.strip_prefix(path).is_some_and(|r| r.starts_with('/'))
    })
}
pub(super) fn has_source(v: &Value, action: &Value) -> bool {
    ["board", "hand", "temp"].iter().any(|k| {
        v["self"][k]
            .as_array()
            .into_iter()
            .flatten()
            .any(|x| x["uid"] == action[1])
    })
}
fn observed(view: &Value, path: &str) -> Option<Value> {
    if path == "/self/command/usable" {
        return view["self"]["command"]
            .get("lit")
            .filter(|v| v.is_boolean())
            .cloned();
    }
    if path == "/self/deployCap" && view["self"]["slotsLeft"].is_number() {
        let used = view["self"]["board"]
            .as_array()?
            .iter()
            .filter(|p| p["kind"] == "chess")
            .count() as i64;
        return Some(json!(view["self"]["slotsLeft"].as_i64()? + used));
    }
    if path == "/choice" {
        return Some(fact(view, path));
    }
    if path == "/self/shop/slots" && !view["self"]["shop"]["offer"].is_null() {
        return None;
    }
    if view.pointer(path)?.is_null() && path != "/self/shop/offer" {
        return None;
    }
    Some(fact(view, path))
}
pub fn conflict(path: &str, predicted: &Value, seen: &Value) -> Value {
    json!({"path":path,"predicted":predicted,"seen":seen})
}
pub fn compare(expected: &Value, view: &Value, random: &BTreeSet<String>) -> Vec<Value> {
    let mut bad = vec![];
    for &path in VISIBLE {
        if path != "/self/bonds" && overlaps(random, path) {
            continue;
        }
        let Some(seen) = observed(view, path) else {
            continue;
        };
        let want = fact(expected, path);
        if path == "/self/bonds" {
            for (id, n) in seen.as_object().into_iter().flatten() {
                if !overlaps(random, &format!("{path}/{id}"))
                    && n.is_number()
                    && want[id].is_number()
                    && !eq(n, &want[id])
                {
                    bad.push(conflict(&format!("{path}/{id}"), &want[id], n));
                }
            }
        } else if (!want.is_null() || matches!(path, "/self/shop/offer" | "/choice"))
            && !eq(&want, &seen)
        {
            bad.push(conflict(path, &want, &seen));
        }
    }
    bad
}
pub fn reject(status: &str, issues: Vec<Value>) -> Value {
    json!({"status":status,"issues":issues,"paths":issues.iter().map(|x|&x["path"]).collect::<Vec<_>>()})
}

impl Reading {
    pub(super) fn shown_layers(&self) -> Value {
        let mut rows = fact(&self.frame["observation"], "/self/bonds");
        let open = |id: &str| {
            let path = format!("/self/bonds/{id}");
            self.frame["unknown"].as_array().is_some_and(|paths| paths.iter().any(|p| *p == path))
        };
        if let Some(rows) = rows.as_object_mut() {
            for (id, layers) in rows {
                if self.bonds_unread || open(id) {
                    *layers = Value::Null;
                }
            }
        }
        rows
    }
    /// Play the action on a game whose random streams are set.
    fn apply(&self, game: Match, action: &Value) -> Result<Match, String> {
        let seat = self.seat;
        if action[0] == "pickCommand" && !game.players[seat].command["records"].is_object() {
            return Err("cannot replace command without the current strategy".into());
        }
        let raw = if matches!(
            action[0].as_str(),
            Some("deploy" | "move" | "turn" | "withdraw" | "reorder")
        ) {
            if self.frame["observation"]["self"]["canArrange"] != true {
                return Err("arrangement not available".into());
            }
            game.plan_move(seat, action)?.action()
        } else {
            if !rows(&self.frame, "legal")?.contains(action)
                && !matches!(action[0].as_str(), Some("pickDiy"))
            {
                return Err("action not in this reading".into());
            }
            action.clone()
        };
        Flow::observed_action(game, seat, self.kind, &raw)
    }
    fn predict(&self, action: &Value) -> Result<Projection, String> {
        let seat = self.seat;
        let mut rolls = rolls(&self.game, seat, |game| self.apply(game, action))?;
        let mut game = rolls.remove(0);
        let before = &self.frame["observation"];
        let mut expected = decision::after_action(&game, seat)?;
        let mut random = BTreeSet::new();
        let mut uncertain_layers = open_layers(&self.game, &game, &rolls, seat);
        let initial = MatchRng::new(1);
        let rolled = game.rng.meta.0 != initial.meta.0
            || game.rng.draft.0 != initial.draft.0
            || game.rng.setup.0 != initial.setup.0
            || game.rng.shop.0 != initial.shop.0
            || game.rng.waves.0 != initial.waves.0;
        if action[0] == "end" && game.rng.meta.0 != initial.meta.0 {
            uncertain_layers.extend(active_layers(&self.game, seat));
        }
        if self.kind == DecisionKind::Card
            && game.state.phase == simcore_match::match_state::Phase::SpDraft
        {
            for card in rows(&game.state.sp, "cards")? {
                if card["team"] != true || !game.sp_card_available(card) {
                    continue;
                }
                let mut alt = game.clone();
                alt.receive_team_card(seat, card);
                varied(
                    &expected,
                    &decision::after_action(&alt, seat)?,
                    "",
                    &mut random,
                );
                varied_layers(&game, &alt, seat, &mut uncertain_layers);
            }
        }
        let first_hidden = game.players[seat].visible_temp().len();
        let mut unseen = BTreeSet::new();
        let print = hidden(&game.players[seat]);
        let mut hidden_paths = BTreeSet::new();
        for alt in rolls {
            let other = decision::after_action(&alt, seat)?;
            varied(&expected, &other, "", &mut random);
            varied(
                &print,
                &hidden(&alt.players[seat]),
                "/hidden",
                &mut hidden_paths,
            );
            for (i, piece) in game.players[seat]
                .temp
                .iter()
                .enumerate()
                .skip(first_hidden)
            {
                if piece.as_ref().map(|p| &p.id)
                    != alt.players[seat]
                        .temp
                        .get(i)
                        .and_then(Option::as_ref)
                        .map(|p| &p.id)
                {
                    unseen.insert(i);
                }
            }
        }
        if !uncertain_layers.is_empty()
            && (random.contains("/self/hand") || random.contains("/self/board"))
        {
            unread_gain_layers(&game, &mut uncertain_layers);
        }
        random.extend(uncertain_layers.iter().cloned());
        forget_unseen(&mut game, seat, &unseen);
        for path in ["/self/hand", "/self/temp"] {
            if expected
                .pointer(path)
                .and_then(Value::as_array)
                .is_some_and(|ps| ps.iter().any(|p| p["id"] == ""))
            {
                random.insert(path.to_owned());
            }
        }
        let known = self.shown_layers();
        for id in fact(&expected, "/self/bonds")
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, _)| k)
        {
            if !known[id].is_number() {
                random.insert(format!("/self/bonds/{id}"));
            }
        }
        if self.bonds_unread {
            random.insert("/self/bonds".into());
        }
        for k in ["nextEnemies", "boss", "factions", "allies"] {
            expected[k] = before[k].clone();
        }
        if before["self"]["lp"].is_null() {
            expected["self"]["lp"] = Value::Null;
        }
        if overlaps(&random, "/self/shop/slots")
            && expected["self"]["command"]["targetType"] == "SHOP_SLOT"
        {
            // Roll-dependent command targets can all be absent in a finite sample.
            random.insert("/self/command/usable".into());
            random.insert("/self/command/targets".into());
        }
        let was_covered = !before["self"]["shop"]["offer"].is_null();
        if was_covered && action[0] == "pickReward" {
            if !expected["self"]["shop"]["offer"].is_null() {
                random.insert("/self/shop/offer/slots".into());
            } else {
                random.insert("/self/shop/slots".into());
                random.insert("/self/command/usable".into());
            }
        }
        if self.frame["unknown"]
            .as_array()
            .is_some_and(|paths| paths.iter().any(|p| p == "/self/command/usable"))
        {
            random.insert("/self/command/usable".into());
        }
        let mut checks = vec![];
        if action[0] == "end" {
            checks.push("/battle".to_owned());
        } else if self.kind != DecisionKind::Prep {
            checks.push("/choice".to_owned());
        } else {
            for &path in VISIBLE {
                if (!overlaps(&random, path) || gear::AREAS.contains(&path))
                    && !eq(&fact(before, path), &fact(&expected, path))
                {
                    checks.push(path.to_owned());
                }
            }
            if action[0] == "useCommand" {
                for path in [
                    "/self/shop/slots",
                    "/self/hand",
                    "/self/temp",
                    "/self/board",
                ] {
                    if overlaps(&random, path) {
                        checks.push(path.into());
                    }
                }
            }
            if matches!(
                action[0].as_str(),
                Some("sell" | "equip" | "destroy")
            ) && has_source(before, action)
                && !has_source(&expected, action)
            {
                checks.push("/source".to_owned());
            }
            if action[0] == "refresh" || action[0] == "reorder" {
                checks.push(
                    if action[0] == "refresh" {
                        "/self/shop/slots"
                    } else {
                        "/self/hand"
                    }
                    .to_owned(),
                )
            }
        }
        checks.sort();
        checks.dedup();
        Ok(Projection {
            game,
            expected,
            random,
            uncertain_layers,
            checks,
            unseen,
            hidden: hidden_paths,
            rolled,
        })
    }
    // A bond row first shown by this action fixes its earlier unread layers:
    // replay the roll from the count that reproduces the shown layers.
    fn sample(
        &self,
        action: &Value,
        seed: u32,
        arrivals: &BTreeSet<String>,
        shown: &[(String, f64)],
    ) -> Result<Option<Match>, String> {
        let play = |base| roll_toward(base, seed, arrivals, |game| self.apply(game, action));
        let game = play(self.game.clone())?;
        if shown.is_empty() {
            return Ok(Some(game));
        }
        let seat = self.seat;
        let mut base = self.game.clone();
        let ps = &mut base.players[seat];
        for (id, seen) in shown {
            let prior = ps.layers.get(id).copied().unwrap_or_default();
            let got = game.players[seat]
                .layers
                .get(id)
                .copied()
                .unwrap_or_default();
            let fixed = prior + seen - got;
            if fixed < 0. {
                return Ok(None);
            }
            ps.layers.insert(id.clone(), fixed);
        }
        ps.bonds = compute_bonds(&base.gd, ps);
        play(base).map(Some)
    }
    pub fn project(&self, action: &Value) -> Result<Value, String> {
        let p = self.predict(action)?;
        let mut expected = p.expected;
        for path in self.frame["unknown"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            mask(&mut expected, path);
        }
        for path in &p.random {
            mask(&mut expected, path);
        }
        let mut out = json!({"expected":expected,"readback":p.random,"checks":p.checks});
        if action[0] == "end" {
            out["replay"] =
                crate::replay::freeze(&self.game, self.seat, &self.frame["observation"]);
        }
        Ok(out)
    }
    fn resolve_overflow(
        &self,
        action: &Value,
        view: &Value,
        p: &mut Projection,
    ) -> Result<(), String> {
        let seat = self.seat;
        let mut matching = None;
        for mut game in rolls(&self.game, seat, |game| self.apply(game, action))? {
            let shown = decision::after_action(&game, seat)?;
            if shown["self"]["shop"]["offer"].is_null() != view["self"]["shop"]["offer"].is_null()
                || ["/self/board", "/self/hand", "/self/temp"]
                    .iter()
                    .any(|path| fact(&shown, path) != fact(view, path))
            {
                continue;
            }
            let warning = &shown["self"]["overflowWarning"];
            if let Some((ref previous, _)) = matching {
                if warning != previous {
                    return Ok(());
                }
            } else {
                let ps = &mut game.players[seat];
                let visible = ps.visible_temp().len();
                for piece in ps.temp.iter_mut().skip(visible).flatten() {
                    if self.game.players[seat].find(piece.uid).is_none() {
                        piece.id.clear();
                    }
                }
                matching = Some((warning.clone(), game));
            }
        }
        if let Some((_, mut game)) = matching {
            p.game.players[seat].temp = std::mem::take(&mut game.players[seat].temp);
            p.game.players[seat].temp_due = std::mem::take(&mut game.players[seat].temp_due);
            p.game.state.uid_seq = p.game.state.uid_seq.max(game.state.uid_seq);
            p.random.remove("/self/overflowWarning");
        }
        Ok(())
    }
    pub fn confirm(
        &self,
        action: &Value,
        view: &Value,
        old: &ledger::Book,
        verified: &[String],
    ) -> Result<Result<ledger::Book, Value>, String> {
        let mut p = self.predict(action)?;
        let before = &self.frame["observation"];
        let seat = self.seat;
        let mut next = old.clone();
        let waiting = |path: &str| Ok(Err(reject("waiting", vec![json!({"path":path})])));
        // An action that opens a page is proven by that page. What it covers is checked once it closes.
        let opens = before["choice"].is_null()
            && !view["choice"].is_null()
            && (p.expected["choice"]["kind"] == view["choice"]["kind"]
                || p.random.contains("/choice"));
        if action[0] == "end" {
            if view["battle"] != true || view["round"] != old.round {
                return waiting("/battle");
            }
        } else if self.kind != DecisionKind::Prep
            || view["self"].is_null()
                && (matches!(
                    action[0].as_str(),
                    Some("pickPersonalChoice" | "pickCommand")
                ) || opens)
        {
            if self.kind == DecisionKind::Prep && view["round"] != old.round {
                return waiting("/round");
            }
            // Passing moves this seat to the back. Everyone else can pass
            // too, returning to the same index with one fewer pass.
            let passed = action[0] == "skipBand"
                && before["choice"]["skipsLeft"]
                    .as_u64()
                    .and_then(|n| n.checked_sub(1))
                    .is_some_and(|n| view["choice"]["skipsLeft"] == n);
            if (view["choice"]["kind"] == before["choice"]["kind"]
                && !passed
                && view["choice"]["idx"] == before["choice"]["idx"]
                && view["choice"]["id"] == before["choice"]["id"])
                || (view["self"].is_null() && view["choice"].is_null())
            {
                return waiting("/choice");
            }
            if view["round"] == old.round && view["self"]["board"].is_array() {
                let before = decision::after_action(&self.game, seat)?;
                let mut misses = Vec::new();
                let mut open = rest_context(old.unknown.union(&old.unread).cloned().collect());
                if p.rolled {
                    let arrivals = gear::arrivals(&self.game, &before, view);
                    let sample = |seed| self.sample(action, seed, &arrivals, &[]);
                    let found = match_rest(seat, !p.hidden.is_empty(), sample, view, open.clone(), &mut misses)?;
                    if let Some((game, expected, ambiguous)) = found {
                        p.game = game;
                        p.expected = expected;
                        p.hidden = ambiguous;
                    }
                }
                if old.has_inventory() {
                    open.extend(p.random.iter().cloned());
                    let mut issues = gear::reconcile(&self.game, &before, &p.expected, &misses, view, &open);
                    issues.retain(|x| !verified.iter().any(|v| x["path"] == *v));
                    if !issues.is_empty() {
                        return Ok(Err(reject("conflict", issues)));
                    }
                }
            }
        } else {
            if view["round"] != old.round || !view["self"].is_object() {
                return waiting("/self");
            }
            let leader = self.game.gd.is_leader_round(old.round);
            for path in [
                if leader { "/teamLp" } else { "/self/lp" },
                "/self/funds",
                "/self/board",
                "/self/hand",
                "/self/temp",
                "/self/shop/level",
                "/self/shop/slots",
            ] {
                if view.pointer(path).is_none_or(Value::is_null) {
                    return waiting(path);
                }
            }
            if compare(before, view, &old.unknown).is_empty()
                && action[0] != "reorder"
                && !p
                    .checks
                    .iter()
                    .any(|x| x == "/source" && !has_source(view, action))
            {
                return Ok(Err(json!({"status":"waiting","paths":p.checks})));
            }
            let mut evidence = false;
            if action[0] == "pickReward"
                && !p.expected["self"]["shop"]["offer"].is_null()
                && !p.random.contains("/self/shop/offer")
                && view["self"]["shop"]["offer"].is_null()
            {
                return waiting("/self/shop/offer");
            }
            for path in &p.checks {
                if path == "/source" {
                    if has_source(view, action) {
                        return waiting(path);
                    }
                    evidence = true;
                    continue;
                }
                let Some(seen) = observed(view, path) else {
                    continue;
                };
                if action[0] == "reorder" && path == "/self/hand" {
                    if view["self"]["hand"][action[2].as_u64().ok_or("missing slot")? as usize]["uid"]
                        != action[1]
                    {
                        return waiting(path);
                    }
                    evidence = true;
                } else if !eq(&seen, &fact(before, path)) {
                    evidence = true;
                }
            }
            // Confirm the outcome against visible changes. Hidden values that differ across matching rolls stay unresolved.
            let known = self.shown_layers();
            let seen = fact(view, "/self/bonds");
            let shown = seen
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(id, n)| {
                    n.is_number() && !known[id.as_str()].is_number() && !self.game.gd.no_stack(id)
                })
                .map(|(id, n)| (id.clone(), n.as_f64().unwrap_or_default()))
                .collect::<Vec<_>>();
            let mut unmatched = old.unknown.clone();
            unmatched.extend(["/self/shop/slots".into(), "/self/shop/offer".into()]);
            unmatched.extend(verified.iter().filter(|path| !overlaps(&p.random, path)).cloned());
            // Roll-dependent command targets can all be absent in a finite sample.
            for path in ["/self/command/usable", "/self/command/targets"] {
                if p.random.contains(path) {
                    unmatched.insert(path.into());
                }
            }
            for id in known.as_object().into_iter().flatten().map(|(k, _)| k) {
                if !known[id].is_number() {
                    unmatched.insert(format!("/self/bonds/{id}"));
                }
            }
            for (id, _) in &shown {
                unmatched.remove(&format!("/self/bonds/{id}"));
            }
            let reproduces = |frame: &Value| {
                frame["self"]["shop"]["offer"].is_null() == view["self"]["shop"]["offer"].is_null()
                    && compare(frame, view, &unmatched).is_empty()
            };
            let mut rolls = Vec::new();
            if !p.hidden.is_empty() || !shown.is_empty() || p.rolled && !reproduces(&p.expected) {
                let arrivals = gear::arrivals(&self.game, before, view);
                let sample = |seed| self.sample(action, seed, &arrivals, &shown);
                let found = matching(seat, !p.hidden.is_empty(), sample, reproduces, &mut rolls)?;
                if let Some((mut game, frame, ambiguous)) = found {
                    forget_unseen(&mut game, seat, &p.unseen);
                    for path in ["/self/shop/slots", "/self/shop/offer"] {
                        if fact(&frame, path) != fact(&p.expected, path) {
                            p.random.insert(path.into());
                        }
                    }
                    for path in VISIBLE {
                        if let (Some(v), Some(slot)) =
                            (frame.pointer(path), p.expected.pointer_mut(path))
                        {
                            *slot = v.clone();
                        }
                    }
                    p.game = game;
                    p.hidden = ambiguous;
                } else if p.random.contains("/self/funds")
                    && view["self"]["funds"].as_f64() != Some(p.game.players[seat].funds)
                {
                    if eq(&view["self"]["funds"], &before["self"]["funds"]) {
                        return waiting("/self/funds");
                    }
                    return Ok(Err(reject(
                        "conflict",
                        vec![json!({"path":"/self/funds","seen":view["self"]["funds"]})],
                    )));
                }
            }
            if p.random.contains("/self/funds") {
                evidence |= !eq(&view["self"]["funds"], &before["self"]["funds"]);
            }
            let mut ignore = p.random.clone();
            ignore.extend(old.unknown.iter().cloned());
            let slots_path = "/self/shop/slots";
            if action[0] == "levelUp"
                && left_vacancy(
                    &before["self"]["shop"]["slots"],
                    &fact(&p.expected, slots_path),
                    &fact(view, slots_path),
                )
            {
                // Shift the known sold cards along with the readable stock.
                if fact(&p.expected, slots_path) != fact(view, slots_path) {
                    let slots = &mut p.game.players[seat].shop.slots;
                    let n = slots.len();
                    slots[..n - 1].rotate_right(1);
                }
                ignore.insert(slots_path.into());
            }
            ignore.extend(old.unread.iter().cloned());
            let issues = gear::reconcile(&self.game, before, &p.expected, &rolls, view, &ignore)
                .into_iter()
                .filter(|x| !verified.iter().any(|v| x["path"] == *v))
                .collect::<Vec<_>>();
            if !issues.is_empty() {
                let pending = issues.iter().all(|issue| {
                    let path = issue["path"].as_str().unwrap();
                    !overlaps(&ignore, path) && eq(&fact(before, path), &issue["seen"])
                });
                return Ok(Err(reject(
                    if pending { "waiting" } else { "conflict" },
                    issues,
                )));
            }
            if !evidence {
                return Ok(Err(json!({"status":"waiting","paths":p.checks})));
            }
            if p.random.contains("/self/overflowWarning") {
                self.resolve_overflow(action, view, &mut p)?;
            }
        }
        if action[0] == "pickBondGroup" {
            next.context["disabledBonds"] = json!(p.game.state.disabled_bonds);
        }
        next.record(&p.game);
        ledger::keep_known(&mut next.player, &old.player, &p.hidden)?;
        next.unknown.extend(p.hidden);
        if p.random.contains("/self/overflowWarning") {
            next.unknown.insert("/self/overflowWarning".into());
        }
        ledger::defer_layers(
            &mut next.player,
            &old.player,
            &mut next.unknown,
            p.uncertain_layers,
        );
        if action[0] == "end" || view["round"] != old.round || !view["self"]["board"].is_array() {
            next.unread.extend(p.random.iter().cloned());
        }
        next.prepared |= p.game.state.phase == simcore_match::match_state::Phase::Prep;
        for path in [
            "/self/pendingFunds",
            "/self/roundGained",
            "/self/itemIncome",
            "/activeTactics",
            "/commandMarks",
            "/activeBounties",
        ] {
            if p.random.contains(path) {
                next.unknown.insert(path.into());
            }
        }
        if p.random.contains("/commandMarks") {
            next.player.command_marks = old.player.command_marks.clone();
        }
        if p.random.contains("/self/pendingFunds") {
            next.player.pending_funds = old.player.pending_funds;
        }
        if p.random.contains("/activeBounties") {
            next.player.bounties = old.player.bounties.clone();
        }
        Ok(Ok(next))
    }
    pub fn moves(
        &self,
        steps: Vec<MoveStep>,
        unsupported: &[String],
    ) -> Result<Vec<MoveStep>, String> {
        if unsupported.is_empty() {
            return Ok(steps);
        }
        if unsupported.iter().any(|op| op != "turn") {
            return Err("only turn can be unsupported".into());
        }
        let seat = self.seat;
        let mut game = self.game.clone();
        let mut out = vec![];
        for step in steps {
            if step.op != "turn" {
                game.play_moves(seat, std::slice::from_ref(&step))?;
                out.push(step);
                continue;
            }
            let mut found = None;
            let ps = &game.players[seat];
            for ((r, c), _) in game.deploy_map_for(ps, None) {
                if ps
                    .board
                    .iter()
                    .any(|(k, _)| simcore_match::board::parse_key(k) == Some((r, c)))
                {
                    continue;
                }
                let Ok(first) = game.plan_move(seat, &json!(["move", step.uid, r, c, step.dir]))
                else {
                    continue;
                };
                let mut trial = game.clone();
                if trial
                    .play_moves(seat, std::slice::from_ref(&first))
                    .is_err()
                {
                    continue;
                }
                let Ok(second) = trial.plan_move(
                    seat,
                    &json!(["move", step.uid, step.row, step.col, step.dir]),
                ) else {
                    continue;
                };
                if trial
                    .play_moves(seat, std::slice::from_ref(&second))
                    .is_ok()
                {
                    found = Some((first, second, trial));
                    break;
                }
            }
            let (a, b, next) = found.ok_or("no legal empty tile for a turn")?;
            out.extend([a, b]);
            game = next;
        }
        Ok(out)
    }
}

fn signature(p: &Value) -> Value {
    let items = p["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| &i["id"])
        .collect::<Vec<_>>();
    json!({"kind":p["kind"],"id":p["id"],"items":items,"count":if p["kind"]=="token"{json!(p["count"].as_i64().unwrap_or(1))}else{Value::Null},"row":p["row"],"col":p["col"],"dir":p["dir"]})
}

fn inventory(view: &Value, path: &str) -> Vec<Value> {
    let mut pieces: Vec<_> = view
        .pointer(path)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| !p.is_null())
        .map(signature)
        .collect();
    pieces.sort_by_cached_key(Value::to_string);
    pieces
}
