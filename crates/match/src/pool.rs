use crate::{array, gamedata::GameData, number, shuffle, truthy};
use serde_json::Value;
use simcore_model::rng::Rng;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct BondChoice {
    pub groups: [Vec<String>; 2],
    pub picked: Option<usize>,
}
impl BondChoice {
    /// Whether this mode opens with a choice between two groups.
    fn offered(gd: &GameData) -> bool {
        gd.is_solo()
    }
    /// The mode's core bonds are split in half. An odd one stays out.
    fn group_size(core: &[String]) -> usize {
        core.len() / 2
    }
    /// Take the groups on an open choice page, if this mode could have dealt them.
    pub fn observed(gd: &GameData, groups: [Vec<String>; 2]) -> Option<Self> {
        let (core, _) = drawable_bonds(gd);
        let size = Self::group_size(&core);
        let mut known = BTreeSet::new();
        (Self::offered(gd)
            && groups.iter().all(|group| group.len() == size)
            && groups
                .iter()
                .flatten()
                .all(|id| core.contains(id) && known.insert(id)))
        .then_some(Self {
            groups,
            picked: None,
        })
    }
}
#[derive(Debug)]
pub struct DisabledBonds {
    pub drawn: Vec<String>,
    pub static_off: Vec<String>,
    pub banned: Vec<String>,
    pub choice: Option<BondChoice>,
}

/// Core and add-on bonds that can appear in this mode.
fn drawable_bonds(gd: &GameData) -> (Vec<String>, Vec<String>) {
    gd.bond_ids
        .iter()
        .filter(|id| {
            gd.bond(id).is_some_and(|b| number(&b["weight"]) > 0.)
                && !gd.mode_inactive_bonds.contains(*id)
        })
        .cloned()
        .partition(|id| truthy(&gd.bond(id).unwrap()["isCore"]))
}

pub fn draw_disabled_bonds(gd: &GameData, rng: &mut Rng) -> DisabledBonds {
    let (n_core, n_addon) = gd.bans(&gd.difficulty());
    let static_off: Vec<_> = gd
        .mode_inactive_bonds
        .iter()
        .filter(|id| gd.bond(id).is_some())
        .cloned()
        .collect();
    let (core, addon) = drawable_bonds(gd);
    let (mut drawn, choice) = if BondChoice::offered(gd) {
        let shuffled = sample(&core, core.len(), rng);
        let (first, rest) = shuffled.split_at(BondChoice::group_size(&core));
        let groups = [first.to_vec(), rest[..first.len()].to_vec()];
        let choice = BondChoice {
            groups,
            picked: None,
        };
        (Vec::new(), Some(choice))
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
    let off: BTreeSet<&str> = drawn.iter().chain(static_off).map(String::as_str).collect();
    gd.stock
        .iter()
        .filter(|p| !p.bonds.is_empty() && p.bonds.iter().all(|id| off.contains(id.as_str())))
        .map(|p| p.id.clone())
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

#[derive(Clone)]
struct DrawProbe {
    wanted: BTreeSet<String>,
    exact: bool,
}

fn lean(probe: Option<&DrawProbe>, weights: &mut [(&str, f64)]) {
    let Some(probe) = probe else {
        return;
    };
    let is_wanted = |id: &str| probe.wanted.contains(id);
    let sum = |on: bool| weights.iter().filter(|(id, _)| is_wanted(id) == on).map(|(_, w)| w.max(0.)).sum::<f64>();
    let (on, off) = (sum(true), sum(false));
    if probe.exact && on > 0. {
        weights.iter_mut().filter(|(id, _)| !is_wanted(id)).for_each(|(_, w)| *w = 0.);
    } else if on > 0. && off > 0. {
        weights.iter_mut().filter(|(id, _)| is_wanted(id)).for_each(|(_, w)| *w *= 99. * off / on);
    } else {
        weights.iter_mut().filter(|(_, w)| *w > 0.).for_each(|(_, w)| *w = 1.);
    }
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
    // Match snapshots share the sorted inventory until a purchase or return.
    entries: Arc<BTreeMap<String, Entry>>,
    pub banned: Vec<String>,
    probe: Option<DrawProbe>,
}

impl SharedPool {
    pub fn new(gd: Arc<GameData>, banned: &[String]) -> Self {
        let ban: BTreeSet<_> = banned.iter().cloned().collect();
        let entries = gd
            .stock
            .iter()
            .filter(|p| p.copies > 0 && !ban.contains(&p.id))
            .map(|p| {
                let entry = Entry {
                    cap: p.copies,
                    left: p.copies,
                    tier: p.tier,
                    tier_exempt: false,
                };
                (p.id.clone(), entry)
            })
            .collect();
        Self {
            entries: Arc::new(entries),
            banned: ban.into_iter().collect(),
            probe: None,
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
        let Some(e) = Arc::make_mut(&mut self.entries)
            .get_mut(id)
            .filter(|_| n > 0)
        else {
            return 0;
        };
        let taken = if overdraw { n } else { n.min(e.left.max(0)) };
        e.left -= taken;
        taken
    }
    pub fn refill(&mut self) {
        Arc::make_mut(&mut self.entries).values_mut().for_each(|e| e.left = e.cap);
    }
    pub fn give(&mut self, id: &str, n: i32) -> i32 {
        let Some(e) = Arc::make_mut(&mut self.entries)
            .get_mut(id)
            .filter(|_| n > 0)
        else {
            return 0;
        };
        let given = n.min(e.cap - e.left);
        e.left += given;
        given
    }
    fn eligible<'b>(&'b self, opts: &RollOptions<'b>) -> Vec<(&'b str, f64)> {
        let mut eligible: Vec<_> = self
            .entries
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
            .map(|(id, e, _)| (id.as_str(), if opts.ignore_counts { 1. } else { f64::from(e.left) }))
            .collect();
        lean(self.probe.as_ref(), &mut eligible);
        eligible
    }
    pub fn roll<'b>(&'b self, rng: &mut Rng, opts: &RollOptions<'b>) -> Option<&'b str> {
        self.chess_draw(opts)(rng)
    }

    // Taking stock happens on acquisition. Within one shop roll every fresh chess
    // slot uses the same ordered, weighted candidates, each with its own draw.
    pub(crate) fn chess_draw<'b>(
        &'b self,
        opts: &RollOptions<'b>,
    ) -> impl Fn(&mut Rng) -> Option<&'b str> + use<'b> {
        let eligible = self.eligible(opts);
        let total: f64 = eligible.iter().map(|p| p.1).sum();
        move |rng| {
            if total <= 0. {
                return None;
            }
            let mut draw = rng.draw() * total;
            for &(id, count) in &eligible {
                draw -= count;
                if draw < 0. {
                    return Some(id);
                }
            }
            eligible.last().map(|p| p.0)
        }
    }
    pub fn snapshot(&self) -> BTreeMap<&str, i32> {
        self.entries
            .iter()
            .map(|(id, e)| (id.as_str(), e.left.max(0)))
            .collect()
    }
}

/// Equipment ownership is supplied at the call site from all seats' board, hand and temp.
#[derive(Clone)]
pub struct SharedItemPool {
    gd: Arc<GameData>,
    probe: Option<DrawProbe>,
}
impl SharedItemPool {
    pub fn new(gd: Arc<GameData>) -> Self {
        Self { gd, probe: None }
    }
    pub fn cap(&self, id: &str) -> Option<i32> {
        self.gd.item_pool_copies(id)
    }
    pub fn need(&self, id: &str) -> i32 {
        if self.gd.is_golden(id) { 2 } else { 1 }
    }
    fn owned_copies<'b>(
        &'b self,
        owned: &'b [&'b Value],
    ) -> impl Iterator<Item = (Cow<'b, str>, i32)> {
        owned
            .iter()
            .flat_map(|piece| {
                std::iter::once(*piece)
                    .filter(|p| p["kind"] == "item")
                    .chain(array(&piece["items"]).iter())
            })
            .filter_map(|p| p["id"].as_str())
            .flat_map(|id| match self.gd.fused_from(id) {
                Some([one, other]) => [Some(one.as_str()), Some(other.as_str())],
                None => [Some(id), None],
            })
            .flatten()
            .map(|id| (self.gd.base_id_of(id), self.need(id)))
    }
    pub fn held(&self, id: &str, owned: &[&Value]) -> i32 {
        let base = self.gd.base_id_of(id);
        self.owned_copies(owned)
            .filter(|(id, _)| *id == base)
            .map(|(_, copies)| copies)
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
    /// What an equipment slot of the shop can show, weighted by the copies left of each item.
    pub fn shop_weights(&self, max_tier: i32, owned: &[&Value]) -> Vec<(&str, f64)> {
        let mut held = BTreeMap::new();
        for (id, copies) in self.owned_copies(owned) {
            *held.entry(id).or_insert(0) += copies;
        }
        self.gd
            .shop_items_by_tier
            .range(..=max_tier)
            .flat_map(|(_, ids)| ids)
            .filter_map(|id| {
                let left = self.cap(id)? - held.get(id.as_str()).copied().unwrap_or(0);
                (left > 0).then_some((id.as_str(), f64::from(left)))
            })
            .collect()
    }
    /// Draw an available copy at or below shop level, excluding `replaced`.
    /// The weights are estimates based on the stock remaining at this shop level.
    pub fn roll_shop_item(
        &self,
        rng: &mut Rng,
        max_tier: i32,
        owned: &[&Value],
        replaced: Option<&str>,
    ) -> Option<&str> {
        let mut weights = self.shop_weights(max_tier, owned);
        weights.retain(|(id, _)| Some(*id) != replaced);
        lean(self.probe.as_ref(), &mut weights);
        crate::waves::weighted_pick(rng, &weights).copied()
    }
    pub fn pick<'b>(
        &self,
        rng: &mut Rng,
        ids: &[&'b str],
        weights: Option<&BTreeMap<&str, f64>>,
        owned: &[&Value],
    ) -> Option<&'b str> {
        let mut seen = BTreeSet::new();
        let mut pairs: Vec<_> = ids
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
        lean(self.probe.as_ref(), &mut pairs);
        crate::waves::weighted_pick(rng, &pairs).copied()
    }
}

impl crate::match_state::Match {
    /// Bias samples toward rare outcomes for projection. Pass `None` to restore ordinary draws.
    pub fn probe_draws(&mut self, wanted: Option<BTreeSet<String>>) {
        self.set_probe(wanted.map(|wanted| DrawProbe { wanted, exact: false }));
    }

    pub fn probe_candidates(&mut self, wanted: BTreeSet<String>) {
        self.set_probe(Some(DrawProbe { wanted, exact: true }));
    }

    fn set_probe(&mut self, probe: Option<DrawProbe>) {
        self.pool.probe.clone_from(&probe);
        self.item_pool.probe = probe;
    }

    /// Pick from a weighted table of ids.
    pub(crate) fn weighted_id(&mut self, mut pairs: Vec<(&str, f64)>) -> Option<String> {
        lean(self.item_pool.probe.as_ref(), &mut pairs);
        crate::waves::weighted_pick(&mut self.rng.meta, &pairs).map(|id| (*id).to_owned())
    }

    /// Whether an event of this chance happens.
    pub(crate) fn chance(&mut self, chance: f64) -> bool {
        let probe = self.item_pool.probe.is_some() && chance > 0. && chance < 1.;
        self.rng.meta.draw() < if probe { 0.5 } else { chance }
    }
}

#[test]
fn candidate_probes_select_the_chain_only_where_eligible() {
    let probe = DrawProbe {
        wanted: BTreeSet::from(["giver".into(), "gift".into()]),
        exact: true,
    };
    for id in ["giver", "gift"] {
        let mut pool = [(id, 0.01), ("other", 99.)];
        lean(Some(&probe), &mut pool);
        assert_eq!(pool, [(id, 0.01), ("other", 0.)]);
    }
    let mut unavailable = [("gift", 0.), ("other", 9.)];
    lean(Some(&probe), &mut unavailable);
    assert_eq!(unavailable, [("gift", 0.), ("other", 1.)]);
}

#[test]
fn inventory_snapshots_isolate_takes_and_returns() {
    let gd = GameData::new(
        Arc::new(serde_json::json!({"chess":{"unit":{"tier":1,"visible":true}}})),
        "mode_single_20",
    );
    let original = SharedPool::new(Arc::new(gd), &[]);
    let initial = original.left("unit");
    let mut bought = original.clone();
    assert_eq!(bought.take("unit", 1, false), 1);
    let mut sold = bought.clone();
    assert_eq!(sold.give("unit", 1), 1);
    assert_eq!(original.left("unit"), initial);
    assert_eq!(bought.left("unit"), initial - 1);
    assert_eq!(sold.left("unit"), initial);
}
