use crate::{array, gamedata::GameData, number, pick, shuffle, truthy};
use serde_json::Value;
use simcore_model::rng::Rng;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct BondChoice {
    pub groups: [Vec<String>; 2],
    pub picked: Option<usize>,
}
#[derive(Debug)]
pub struct DisabledBonds {
    pub drawn: Vec<String>,
    pub static_off: Vec<String>,
    pub banned: Vec<String>,
    pub choice: Option<BondChoice>,
}

pub fn draw_disabled_bonds(gd: &GameData, rng: &mut Rng) -> DisabledBonds {
    let (n_core, n_addon) = gd.bans(&gd.difficulty());
    let static_off: Vec<_> = gd
        .mode_inactive_bonds
        .iter()
        .filter(|id| gd.bond(id).is_some())
        .cloned()
        .collect();
    let (core, addon): (Vec<_>, Vec<_>) = gd
        .bond_ids
        .iter()
        .filter(|id| {
            gd.bond(id).is_some_and(|b| number(&b["weight"]) > 0.)
                && !gd.mode_inactive_bonds.contains(*id)
        })
        .cloned()
        .partition(|id| truthy(&gd.bond(id).unwrap()["isCore"]));
    let (mut drawn, choice) = if gd.regulation_bond_draw() {
        let shuffled = sample(&core, core.len(), rng);
        let half = core.len() / 2;
        if gd.is_solo() {
            (
                Vec::new(),
                Some(BondChoice {
                    groups: [shuffled[..half].to_vec(), shuffled[half..2 * half].to_vec()],
                    picked: None,
                }),
            )
        } else {
            (shuffled.into_iter().take(n_core as usize).collect(), None)
        }
    } else {
        (sample(&core, n_core as usize, rng), None)
    };
    drawn.extend(sample(&addon, n_addon as usize, rng));
    drawn.sort();
    let banned = banned_chess_for_bonds(gd, &drawn, &static_off);
    DisabledBonds {
        drawn,
        static_off,
        banned,
        choice,
    }
}

pub fn banned_chess_for_bonds(
    gd: &GameData,
    drawn: &[String],
    static_off: &[String],
) -> Vec<String> {
    let off = drawn.iter().chain(static_off).map(String::as_str).collect();
    gd.visible_chess
        .iter()
        .filter(|id| gd.bonds_exclude(gd.chess(id).unwrap(), &off))
        .cloned()
        .collect()
}

fn sample<T: Clone>(items: &[T], n: usize, rng: &mut Rng) -> Vec<T> {
    let mut items = items.to_vec();
    shuffle(rng, &mut items);
    items.truncate(n);
    items
}

#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub cap: i32,
    pub left: i32,
    pub tier: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tier_exempt: bool,
}

type EntryFilter<'a> = dyn Fn(&str, &Entry) -> bool + 'a;
pub struct RollOptions<'a> {
    pub max_tier: i32,
    pub tier: Option<i32>,
    pub filter: Option<&'a EntryFilter<'a>>,
    pub extra: &'a [(String, Entry)],
    pub ignore_counts: bool,
}
impl Default for RollOptions<'_> {
    fn default() -> Self {
        Self {
            max_tier: 6,
            tier: None,
            filter: None,
            extra: &[],
            ignore_counts: false,
        }
    }
}

#[derive(Clone)]
pub struct SharedPool {
    gd: Arc<GameData>,
    // The constructor inserts in visibleChess order (sorted).
    entries: BTreeMap<String, Entry>,
    pub banned: Vec<String>,
}

impl SharedPool {
    pub fn new(gd: Arc<GameData>, banned: &[String]) -> Self {
        let ban: BTreeSet<_> = banned.iter().cloned().collect();
        let entries = gd
            .visible_chess
            .iter()
            .filter(|id| !ban.contains(*id))
            .filter_map(|id| {
                let cap = gd.pool_copies(id);
                (cap > 0).then(|| {
                    (
                        id.clone(),
                        Entry {
                            cap,
                            left: cap,
                            tier: gd.tier_of(id),
                            tier_exempt: false,
                        },
                    )
                })
            })
            .collect();
        Self {
            gd,
            entries,
            banned: ban.into_iter().collect(),
        }
    }
    pub fn restore(gd: Arc<GameData>, banned: Vec<String>, entries: Vec<(String, Entry)>) -> Self {
        Self {
            gd,
            banned,
            entries: entries.into_iter().collect(),
        }
    }
    pub fn entries(&self) -> impl Iterator<Item = (&String, &Entry)> {
        self.entries.iter()
    }
    pub fn has(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }
    pub fn cap(&self, id: &str) -> i32 {
        self.entries.get(id).map_or(0, |e| e.cap)
    }
    pub fn left(&self, id: &str) -> i32 {
        self.entries.get(id).map_or(0, |e| e.left.max(0))
    }
    pub fn take(&mut self, id: &str, n: i32, overdraw: bool) -> i32 {
        let Some(e) = self.entries.get_mut(id).filter(|_| n > 0) else {
            return 0;
        };
        let taken = if overdraw { n } else { n.min(e.left.max(0)) };
        e.left -= taken;
        taken
    }
    pub fn give(&mut self, id: &str, n: i32) -> i32 {
        let Some(e) = self.entries.get_mut(id).filter(|_| n > 0) else {
            return 0;
        };
        let given = n.min(e.cap - e.left);
        e.left += given;
        given
    }
    fn eligible<'b>(&'b self, opts: &RollOptions<'b>) -> Vec<(&'b str, i32)> {
        self.entries
            .iter()
            .map(|(id, e)| (id, e, false))
            .chain(opts.extra.iter().map(|(id, e)| (id, e, true)))
            .filter(|(id, e, extra)| {
                (opts.ignore_counts || e.left > 0)
                    && opts.tier.map_or(
                        e.tier <= opts.max_tier || (*extra && e.tier_exempt),
                        |tier| e.tier == tier,
                    )
                    && opts.filter.is_none_or(|f| f(id, e))
            })
            .map(|(id, e, _)| (id.as_str(), if opts.ignore_counts { 1 } else { e.left }))
            .collect()
    }
    pub fn roll<'b>(&'b self, rng: &mut Rng, opts: &RollOptions<'b>) -> Option<&'b str> {
        let eligible = self.eligible(opts);
        let total: f64 = eligible.iter().map(|p| f64::from(p.1)).sum();
        if total <= 0. {
            return None;
        }
        let mut draw = rng.draw() * total;
        for &(id, count) in &eligible {
            draw -= f64::from(count);
            if draw < 0. {
                return Some(id);
            }
        }
        eligible.last().map(|p| p.0)
    }
    pub fn tier_shares(&self, max_tier: i32) -> BTreeMap<i32, f64> {
        let mut tiers = BTreeMap::new();
        for e in self
            .entries
            .values()
            .filter(|e| e.tier <= max_tier && e.left > 0)
        {
            *tiers.entry(e.tier).or_insert(0.) += f64::from(e.left);
        }
        let total: f64 = tiers.values().sum();
        for n in tiers.values_mut() {
            *n /= total;
        }
        tiers
    }
    pub fn roll_item(
        &self,
        rng: &mut Rng,
        max_tier: i32,
        stock: Option<&SharedItemPool>,
        owned: &[&Value],
        bias: &BTreeSet<&str>,
    ) -> Option<&str> {
        let shares = self.tier_shares(max_tier);
        let mut draw = rng.draw();
        let tier = if shares.is_empty() {
            1 + (draw * f64::from(max_tier.max(1))).floor() as i32
        } else {
            shares
                .iter()
                .find_map(|(&tier, share)| {
                    draw -= share;
                    (draw < 0.).then_some(tier)
                })
                .unwrap_or_else(|| *shares.last_key_value().unwrap().0)
        };
        for tier in (1..=tier).rev().chain(tier + 1..=6) {
            let Some(ids) = self.gd.shop_items_by_tier.get(&tier) else {
                continue;
            };
            let mut list: Vec<_> = ids
                .iter()
                .map(String::as_str)
                .filter(|id| stock.is_none_or(|stock| stock.can_gain(id, owned)))
                .collect();
            if list.is_empty() {
                continue;
            }
            if !bias.is_empty() {
                let biased: Vec<_> = list
                    .iter()
                    .copied()
                    .filter(|id| {
                        self.gd
                            .item(id)
                            .and_then(|rec| rec["giveBondId"].as_str())
                            .is_some_and(|b| bias.contains(b))
                    })
                    .collect();
                if !biased.is_empty() {
                    list = biased;
                }
            }
            return if let Some(stock) = stock {
                stock.pick(rng, &list, None, owned)
            } else {
                pick(rng, &list).copied()
            };
        }
        None
    }
    pub fn snapshot(&self) -> BTreeMap<&str, i32> {
        self.entries
            .iter()
            .map(|(id, e)| (id.as_str(), e.left.max(0)))
            .collect()
    }
    pub fn total_left(&self) -> i32 {
        self.entries.values().map(|e| e.left.max(0)).sum()
    }
}

/// Equipment ownership is supplied at the call site from all seats' board, hand and temp.
#[derive(Clone)]
pub struct SharedItemPool {
    gd: Arc<GameData>,
    debt: Vec<(String, i32)>,
}
impl SharedItemPool {
    pub fn new(gd: Arc<GameData>) -> Self {
        Self {
            gd,
            debt: Vec::new(),
        }
    }
    pub fn restore(gd: Arc<GameData>, debt: Vec<(String, i32)>) -> Self {
        Self { gd, debt }
    }
    pub fn debt(&self) -> &[(String, i32)] {
        &self.debt
    }
    pub fn cap(&self, id: &str) -> Option<i32> {
        self.gd.item_pool_copies(id)
    }
    pub fn need(&self, id: &str) -> i32 {
        if self.gd.is_golden(id) { 2 } else { 1 }
    }
    pub fn held(&self, id: &str, owned: &[&Value]) -> i32 {
        let base = self.gd.base_id_of(id);
        owned
            .iter()
            .flat_map(|piece| {
                std::iter::once(*piece)
                    .filter(|p| p["kind"] == "item")
                    .chain(array(&piece["items"]).iter())
            })
            .filter_map(|p| p["id"].as_str())
            .filter(|id| self.gd.base_id_of(id) == base)
            .map(|id| self.need(id))
            .sum()
    }
    /// None represents unlimited stock.
    pub fn raw_left(&self, id: &str, owned: &[&Value]) -> Option<i32> {
        self.cap(id).map(|cap| cap - self.held(id, owned))
    }
    pub fn left(&self, id: &str, owned: &[&Value]) -> Option<i32> {
        self.raw_left(id, owned).map(|n| n.max(0))
    }
    pub fn can_gain(&self, id: &str, owned: &[&Value]) -> bool {
        self.left(id, owned).is_none_or(|n| n >= self.need(id))
    }
    pub fn debt_of(&self, id: &str) -> i32 {
        self.debt
            .iter()
            .find(|(key, _)| *key == self.gd.base_id_of(id))
            .map_or(0, |(_, count)| *count)
    }
    pub fn owe(&mut self, id: &str, copies: i32) -> i32 {
        let base = self.gd.base_id_of(id);
        if copies <= 0 || self.cap(&base).is_none() {
            return 0;
        }
        if let Some((_, n)) = self.debt.iter_mut().find(|(key, _)| *key == base) {
            *n += copies;
        } else {
            self.debt.push((base.into_owned(), copies));
        }
        copies
    }
    pub fn repay(&mut self, id: &str, copies: i32) -> i32 {
        let base = self.gd.base_id_of(id);
        let Some(i) = self
            .debt
            .iter()
            .position(|(key, _)| *key == base && copies > 0)
        else {
            return 0;
        };
        let n = copies.min(self.debt[i].1);
        self.debt[i].1 -= n;
        if self.debt[i].1 == 0 {
            self.debt.remove(i);
        }
        n
    }
    pub fn pick<'b>(
        &self,
        rng: &mut Rng,
        ids: &[&'b str],
        weights: Option<&BTreeMap<&str, f64>>,
        owned: &[&Value],
    ) -> Option<&'b str> {
        let mut seen = BTreeSet::new();
        let pairs: Vec<_> = ids
            .iter()
            .copied()
            .filter(|id| seen.insert(*id) && self.can_gain(id, owned))
            .map(|id| {
                (
                    id,
                    weights
                        .map_or(1., |w| w.get(id).copied().unwrap_or(0.))
                        .max(0.),
                )
            })
            .collect();
        if pairs.iter().all(|(_, w)| *w == 0.) {
            return None;
        }
        crate::waves::weighted_pick(rng, &pairs).copied()
    }
}
