use crate::projection::{compare, conflict, fact};
use serde_json::Value;
use simcore_match::match_state::Match;
use std::collections::{BTreeMap, BTreeSet};

pub const AREAS: [&str; 3] = ["/self/board", "/self/hand", "/self/temp"];

type Count = BTreeMap<String, i64>;

/// What a page shows: the operators, the items, and the unmerged pieces that the items are made of.
struct Holding {
    operators: Count,
    items: Count,
    parts: Count,
}

impl Holding {
    fn of(game: &Match, frame: &Value) -> Self {
        let mut held = Self { operators: Count::new(), items: Count::new(), parts: Count::new() };
        let pieces = AREAS.iter().filter_map(|area| frame.pointer(area)?.as_array()).flatten();
        for piece in pieces {
            let worn = piece["items"].as_array().into_iter().flatten().map(|item| (true, item));
            for (item, piece) in [(piece["kind"] == "item", piece)].into_iter().chain(worn) {
                if let Some(id) = piece["id"].as_str().filter(|_| item || piece["kind"] == "chess") {
                    let held = if item { &mut held.items } else { &mut held.operators };
                    *held.entry(id.to_owned()).or_default() += 1;
                }
            }
        }
        for (id, n) in &held.items {
            for (part, copies) in game.item_parts(id) {
                *held.parts.entry(part).or_default() += n * copies as i64;
            }
        }
        held
    }
    /// The parts that came, or those that went the other way round.
    fn gains(&self, before: &Self) -> Count {
        let more = self.parts.iter().map(|(id, n)| (id.clone(), n - before.parts.get(id).unwrap_or(&0)));
        more.filter(|(_, n)| *n > 0).collect()
    }
}

pub fn arrivals(game: &Match, before: &Value, view: &Value) -> BTreeSet<String> {
    let (old, seen) = (Holding::of(game, before), Holding::of(game, view));
    let operators = seen.operators.iter().filter(|(id, n)| old.operators.get(*id).is_none_or(|had| had < n));
    let operators = operators.map(|(id, _)| game.gd.base_id_of(id).into_owned());
    operators.chain(seen.gains(&old).into_keys()).collect()
}

pub fn reconcile(
    game: &Match,
    before: &Value,
    expected: &Value,
    rolls: &[Value],
    view: &Value,
    open: &BTreeSet<String>,
) -> Vec<Value> {
    let mut issues = compare(expected, view, open);
    if !rolls.is_empty() && AREAS.iter().all(|area| view.pointer(area).is_some_and(Value::is_array)) {
        for issue in check(game, before, rolls, view) {
            if !issues.iter().any(|i| i["path"] == issue["path"]) {
                issues.push(issue);
            }
        }
    }
    issues
}

fn check(game: &Match, before: &Value, rolls: &[Value], view: &Value) -> Vec<Value> {
    let (old, seen) = (Holding::of(game, before), Holding::of(game, view));
    let mut candidates: Vec<_> = rolls.iter().map(|frame| (frame, Holding::of(game, frame))).collect();
    if candidates.iter().any(|(_, roll)| roll.operators == seen.operators) {
        candidates.retain(|(_, roll)| roll.operators == seen.operators);
    }
    let parts = seen.parts.values().sum::<i64>();
    let mut issues = Vec::new();
    if candidates.iter().all(|(_, roll)| roll.parts.values().sum::<i64>() > parts) {
        let visible = AREAS.map(|area| (area, fact(view, area)));
        let differences = |frame: &Value| {
            visible.iter().filter_map(|(area, got)| {
                let want = fact(frame, area);
                (want != *got).then_some((*area, want))
            }).collect::<Vec<_>>()
        };
        issues = candidates.iter().map(|(frame, _)| differences(frame)).min_by_key(Vec::len).unwrap_or_default();
    }
    let rolls = || candidates.iter().map(|(_, roll)| roll);
    let total = |parts: Count| parts.values().sum::<i64>();
    let (gained, lost) = (seen.gains(&old), old.gains(&seen));
    let most = |count: &dyn Fn(&Holding) -> Count| rolls().map(|roll| total(count(roll))).max();
    let mut same = rolls().filter(|roll| roll.parts == seen.parts).peekable();
    let mut suspects = BTreeSet::new();
    if Some(total(gained.clone())) > most(&|roll| roll.gains(&old)) {
        suspects.extend(gained.into_keys());
    } else if same.peek().is_some() && same.all(|roll| roll.items != seen.items) {
        let changed = seen.items.iter().filter(|(id, n)| old.items.get(*id) != Some(n));
        suspects.extend(changed.flat_map(|(id, _)| game.item_parts(id).into_keys()));
    }
    if !suspects.is_empty() {
        let suspect = |item: &Value| {
            item["id"].as_str().is_some_and(|id| game.item_parts(id).keys().any(|part| suspects.contains(part)))
        };
        let mut rest = view.clone();
        for area in AREAS {
            for piece in rest.pointer_mut(area).and_then(Value::as_array_mut).into_iter().flatten() {
                if piece["kind"] == "item" && suspect(piece) {
                    *piece = Value::Null;
                } else if let Some(items) = piece.get_mut("items").and_then(Value::as_array_mut) {
                    items.retain(|item| !suspect(item));
                }
            }
        }
        issues.extend(AREAS.map(|area| (area, fact(&rest, area))));
    }
    if Some(total(lost)) > most(&|roll| old.gains(roll)) {
        issues.extend(AREAS.map(|area| (area, fact(before, area))));
    }
    let mut paths = BTreeSet::new();
    issues
        .into_iter()
        .map(|(area, wanted)| (area, wanted, fact(view, area)))
        .filter(|(area, wanted, shown)| wanted != shown && paths.insert(*area))
        .map(|(area, wanted, shown)| conflict(area, &wanted, &shown))
        .collect()
}
