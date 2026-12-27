use crate::{
    array,
    gamedata::GameData,
    player_state::{Piece, PieceKind, PlayerState},
    truthy,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use simcore_season::bonds::{BondRule, CountMode};
pub use simcore_season::bonds::{thresholds_of, tier_for};
use std::{borrow::Cow, collections::BTreeMap};

pub const HARMONY_BOND: &str = "maniShip";
pub const DEPUTY_BOND: &str = "deputShip";
pub const LAYER_CAP: f64 = 999.; // most layers a bond can hold

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BondState {
    pub count: i32,
    pub active: bool,
    pub tier: usize,
    pub layers: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmony: Option<i32>,
}
pub type BondStates = BTreeMap<String, BondState>;

pub fn piece_bonds(gd: &GameData, ps: &PlayerState, piece: &Piece) -> Vec<String> {
    piece_bonds_for_record(gd, ps.chess(gd, &piece.id), piece)
        .into_iter()
        .map(str::to_owned)
        .collect()
}

pub(crate) fn piece_bonds_for_record<'a>(
    gd: &'a GameData,
    rec: Option<&'a Value>,
    piece: &Piece,
) -> Vec<&'a str> {
    let mut out = rec
        .into_iter()
        .flat_map(|r| array(&r["bonds"]))
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let items = piece.items.as_deref().unwrap_or_default();
    if items.len() < 2 {
        return out;
    }
    let records: Vec<_> = items.iter().filter_map(|it| gd.item(&it.id)).collect();
    if records.iter().any(|r| truthy(&r["canGiveBond"])) {
        for r in records.iter().filter(|r| !truthy(&r["canGiveBond"])) {
            let Some(id) = r["giveBondId"].as_str().filter(|id| gd.bond(id).is_some()) else {
                continue;
            };
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

#[derive(Default)]
struct BondMembers {
    board: i32,
    owned: i32,
    variants: i32,
}

struct Member<'a> {
    index: usize,
    base: Cow<'a, str>,
    golden: bool,
    on_board: bool,
}

fn membership<'a>(
    gd: &'a GameData,
    ps: &'a PlayerState,
    pieces: impl Iterator<Item = (bool, &'a Piece)>,
    include_off: bool,
) -> (Vec<BondMembers>, i32) {
    let book = &gd.bond_rules;
    let limit = if include_off {
        book.rules.len()
    } else {
        book.active_len
    };
    let mut members = Vec::new();
    let mut golden_total = 0;
    for (on_board, piece) in pieces.filter(|(_, p)| p.kind == PieceKind::Chess) {
        let base = gd.base_id_of(&piece.id);
        let golden = gd.is_golden(&piece.id);
        golden_total += i32::from(on_board && golden);
        for id in piece_bonds_for_record(gd, ps.chess(gd, &piece.id), piece) {
            if let Some(&index) = book.index.get(id).filter(|&&i| i < limit) {
                members.push(Member {
                    index,
                    base: base.clone(),
                    golden,
                    on_board,
                });
            }
        }
    }
    members.sort_unstable_by(|a, b| a.index.cmp(&b.index).then_with(|| a.base.cmp(&b.base)));
    let mut counts: Vec<_> = (0..limit).map(|_| BondMembers::default()).collect();
    for group in members.chunk_by(|a, b| a.index == b.index && a.base == b.base) {
        let count = &mut counts[group[0].index];
        let (mut normal, mut golden) = (false, false);
        for member in group.iter().filter(|m| m.on_board) {
            golden |= member.golden;
            normal |= !member.golden;
        }
        count.owned += 1;
        count.board += i32::from(normal || golden);
        count.variants += i32::from(normal) + i32::from(golden);
    }
    (counts, golden_total)
}

fn bonus(ps: &PlayerState, id: &str) -> i32 {
    ps.bond_count_bonus
        .get(id)
        .copied()
        .filter(|n| n.fract() == 0. && *n >= i32::MIN as f64 && *n <= i32::MAX as f64)
        .map_or(0, |n| n as i32)
}

fn raw_count(rule: &BondRule, members: &BondMembers, golden: i32, bonus: i32) -> i32 {
    let count = match rule.count {
        CountMode::Board => members.board,
        CountMode::Owned => members.owned,
        CountMode::Golden => golden,
    };
    (count + bonus).max(0)
}

pub(crate) fn off_bond_counts(gd: &GameData, ps: &PlayerState) -> BTreeMap<String, i32> {
    if gd.mode_inactive_bonds.is_empty() {
        return BTreeMap::new();
    }
    let pieces = ps
        .board
        .iter()
        .map(|(_, p)| (true, p))
        .chain(ps.hand.iter().flatten().map(|p| (false, p)));
    let (members, golden) = membership(gd, ps, pieces, true);
    let book = &gd.bond_rules;
    book.rules
        .iter()
        .zip(&members)
        .skip(book.active_len)
        .filter_map(|(rule, members)| {
            let count = raw_count(rule, members, golden, bonus(ps, &rule.id));
            (count > 0).then(|| (rule.id.clone(), count))
        })
        .collect()
}

fn layers_in(ps: &PlayerState, id: &str) -> f64 {
    ps.layers
        .get(id)
        .copied()
        .filter(|n| n.is_finite() && *n > 0.)
        .unwrap_or(0.)
}

pub fn compute_bonds(gd: &GameData, ps: &PlayerState) -> BondStates {
    current_bonds(gd, ps)
        .map(|(rule, bond)| (rule.id.clone(), bond))
        .collect()
}

/// Recompute bonds using an alternate battle-only board slice (e.g. after temporary
/// battle-only command elites or temporary bond equips are applied) without mutating `ps`.
pub fn compute_bonds_with_board(
    gd: &GameData,
    ps: &PlayerState,
    board: &[Piece],
) -> BondStates {
    let pieces = board
        .iter()
        .map(|p| (true, p))
        .chain(ps.hand.iter().flatten().map(|p| (false, p)));
    compute_bonds_from_pieces(gd, ps, pieces)
        .into_iter()
        .map(|(rule, bond)| (rule.id.clone(), bond))
        .collect()
}

/// Keep the seat's map and its keys across preparation steps. Membership is
/// always read *after* eviction and refilling the hand, even for nested hooks.
/// The active prefix of the rule book follows bond_ids, skipping disabled IDs.
pub(crate) fn refresh_bonds<'g>(
    gd: &'g GameData,
    ps: &mut PlayerState,
) -> (Vec<&'g str>, Vec<&'g str>) {
    let mut bonds = std::mem::take(&mut ps.bonds);
    let (mut activated, mut deactivated) = (Vec::new(), Vec::new());
    let mut rows = current_bonds(gd, ps).peekable();
    for id in &gd.bond_ids {
        let (was, now) = if let Some((_, next)) = rows.next_if(|(rule, _)| rule.id == *id) {
            let active = next.active;
            let old = if let Some(previous) = bonds.get_mut(id) {
                std::mem::replace(previous, next).active
            } else {
                bonds.insert(id.clone(), next);
                false
            };
            (old, active)
        } else {
            (bonds.remove(id).is_some_and(|b| b.active), false)
        };
        if ps.alive && was != now {
            if now {
                activated.push(id.as_str());
            } else {
                deactivated.push(id.as_str());
            }
        }
    }
    drop(rows);
    // A restored seat may have contained keys outside this season.
    if bonds.len() != gd.bond_rules.active_len {
        bonds.retain(|id, _| gd.bond_rules.index.contains_key(id));
    }
    ps.bonds = bonds;
    (activated, deactivated)
}

fn current_bonds<'g: 'a, 'a>(
    gd: &'g GameData,
    ps: &'a PlayerState,
) -> std::vec::IntoIter<(&'g BondRule, BondState)> {
    let pieces = ps
        .board
        .iter()
        .map(|(_, p)| (true, p))
        .chain(ps.hand.iter().flatten().map(|p| (false, p)));
    compute_bonds_from_pieces(gd, ps, pieces).into_iter()
}

fn compute_bonds_from_pieces<'g: 'a, 'a>(
    gd: &'g GameData,
    ps: &'a PlayerState,
    pieces: impl Iterator<Item = (bool, &'a Piece)>,
) -> Vec<(&'g BondRule, BondState)> {
    let (members, golden) = membership(gd, ps, pieces, false);
    let book = &gd.bond_rules;
    let harmony = book
        .index
        .get(HARMONY_BOND)
        .filter(|&&i| i < book.active_len)
        .is_some_and(|&i| {
            let rule = &book.rules[i];
            rule.tier(raw_count(
                rule,
                &members[i],
                golden,
                bonus(ps, HARMONY_BOND),
            )) > 0
        });
    book.rules.iter().zip(members).map(move |(rule, members)| {
        let id = &rule.id;
        let extra = bonus(ps, id);
        let harmony = harmony && rule.core && members.board > 0;
        let count = raw_count(rule, &members, golden, extra) + i32::from(harmony);
        let mut tier = rule.tier(count);
        if id == DEPUTY_BOND && tier > 0 {
            let variants = members.variants + extra;
            tier = rule
                .thresholds
                .iter()
                .enumerate()
                .skip(1)
                .filter_map(|(i, &th)| (f64::from(variants) >= th).then_some(i + 1))
                .next_back()
                .unwrap_or(1);
        }
        (
            rule,
            BondState {
                count,
                active: tier > 0,
                tier,
                layers: layers_in(ps, id),
                harmony: harmony.then_some(1),
            },
        )
    })
    .collect()
}

pub fn activated_layers(bonds: &BondStates) -> f64 {
    // `sum` starts from -0.0, which JSON output would show.
    bonds
        .values()
        .filter(|b| b.active)
        .fold(0., |sum, b| sum + b.layers)
}

// The part of `gain` that still fits under the layer cap.
pub fn layer_gain_room(before: f64, gain: f64) -> f64 {
    let before = if before.is_finite() {
        before.max(0.)
    } else {
        0.
    };
    gain.max(0.).min((LAYER_CAP - before).max(0.))
}

/// Bond list used by settlement.
pub(crate) fn bond_list(gd: &GameData, bonds: &BondStates) -> Vec<Value> {
    let mut rows: Vec<_> = bonds
        .iter()
        .filter(|(_, b)| b.count > 0 || b.layers > 0. || b.active)
        .map(|(id, b)| {
            (
                gd.bond_ids.iter().position(|key| key == id).unwrap_or(99),
                id,
                b,
            )
        })
        .collect();
    rows.sort_by(|(ai, _, a), (bi, _, b)| {
        b.active
            .cmp(&a.active)
            .then_with(|| {
                b.layers
                    .partial_cmp(&a.layers)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| ai.cmp(bi))
    });
    rows.into_iter().map(|(_, id, b)| {
        let mut row = json!({"bondId":id,"count":b.count,"active":b.active,"tier":b.tier,"layers":b.layers});
        if let Some(harmony) = b.harmony.filter(|&n| n > 0) {
            row["harmony"] = json!(harmony);
        }
        row
    }).collect()
}

pub fn bonds_with_gains(bonds: &BondStates, gains: &BTreeMap<String, f64>) -> BondStates {
    let mut out = bonds.clone();
    for (id, n) in gains {
        if let Some(b) = out.get_mut(id) {
            b.layers += layer_gain_room(b.layers, n.floor());
        }
    }
    out
}

pub fn bond_snapshot(bonds: &BondStates) -> Value {
    Value::Object(
        bonds
            .iter()
            .map(|(id, b)| {
                (
                    id.clone(),
                    json!({
                        "count":b.count, "active":b.active, "tier":b.tier, "layers":b.layers
                    }),
                )
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn refresh_reuses_keys_and_reports_changes_in_season_order() {
        let gd = GameData::new(
            Arc::new(json!({"bonds":{
                "z":{"thresholds":[1]}, "a":{"thresholds":[1]}, "x":{"thresholds":[1]}
            }})),
            "",
        );
        let seat = serde_json::from_value(json!({"playerId":"p","seat":0})).unwrap();
        let mut ps = PlayerState::new(&gd, seat).unwrap();
        let key = ps.bonds.get_key_value("z").unwrap().0.as_ptr();
        ps.bonds.remove("a");
        ps.bond_count_bonus.insert("z".into(), 2.);
        ps.bond_count_bonus.insert("a".into(), 1.);
        let expected: Vec<_> = gd
            .bond_ids
            .iter()
            .filter(|id| *id != "x")
            .map(String::as_str)
            .collect();
        assert_eq!(refresh_bonds(&gd, &mut ps), (expected.clone(), vec![]));
        assert_eq!(ps.bonds.get_key_value("z").unwrap().0.as_ptr(), key);
        ps.layers.insert("z".into(), 8.);
        assert_eq!(refresh_bonds(&gd, &mut ps), (vec![], vec![]));
        assert_eq!(
            bond_snapshot(&ps.bonds),
            bond_snapshot(&compute_bonds(&gd, &ps))
        );
        ps.bond_count_bonus.clear();
        assert_eq!(refresh_bonds(&gd, &mut ps), (vec![], expected));
        ps.alive = false;
        ps.bond_count_bonus.insert("x".into(), 1.);
        assert_eq!(refresh_bonds(&gd, &mut ps), (vec![], vec![]));
        assert!(ps.bonds["x"].active);
    }

    #[test]
    fn lineup_counts_distinct_bases_and_deputy_counts_board_forms() {
        let gd = GameData::new(
            Arc::new(json!({
                "bonds": {
                    "maniShip":{"thresholds":[1]},
                    "deputShip":{"thresholds":[1,2]},
                    "core":{"thresholds":[1,2,3],"countMode":"BOARD_AND_DECK","isCore":true},
                    "gold":{"thresholdTemplate":"count_threshold_upward_golden","thresholds":[2]},
                    "down":{"thresholdTemplate":"count_threshold_downward","activeCount":1,"maxCount":2}
                },
                "chess": {
                    "a":{"bonds":["maniShip","deputShip","core","down"]},
                    "a_gold":{"baseId":"a","isGolden":true,"bonds":["deputShip","core"]},
                    "b":{"bonds":["core","down"]}
                }
            })),
            "",
        );
        let seat = serde_json::from_value(json!({"playerId":"p","seat":0})).unwrap();
        let mut ps = PlayerState::new(&gd, seat).unwrap();
        let piece = |uid, id| {
            serde_json::from_value::<Piece>(json!({
                "uid":uid, "id":id, "kind":"chess", "poolCopies":1, "boughtRound":1, "meta":{}
            }))
            .unwrap()
        };
        let board = [piece(1_u64, "a"), piece(2, "a_gold"), piece(3, "a_gold")];
        let hand = [piece(4, "a"), piece(5, "b")];
        ps.board = board
            .into_iter()
            .enumerate()
            .map(|(i, p)| (format!("9,{}", i + 2), p))
            .collect();
        ps.hand = hand.into_iter().map(Some).collect();
        let computed = compute_bonds(&gd, &ps);
        assert_eq!(computed["core"].count, 3);
        assert_eq!(computed["core"].harmony, Some(1));
        assert_eq!(computed["deputShip"].count, 1);
        assert_eq!(computed["deputShip"].tier, 2);
        assert_eq!(computed["gold"].count, 2);
        assert_eq!(computed["down"].count, 1);
        assert_eq!(computed["down"].tier, 1);
    }
}
