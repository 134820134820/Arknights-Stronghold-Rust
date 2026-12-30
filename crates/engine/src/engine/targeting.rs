use super::*;
use crate::grid::rotate_offset;
use simcore_model::attack_selectors;
use std::{borrow::Cow, cell::OnceCell, cmp::Ordering};

fn excludes_cast_target(buff: &Buff, caster: usize, without: &[&str], without_own: &[&str]) -> bool {
    let key = buff.status_key();
    without.contains(&key) || buff.source == Some(caster) && without_own.contains(&key)
}

#[test]
fn cast_exclusions_use_effect_identity_and_source_scope() {
    use simcore_model::skill_cast_trigger::{CastTarget, cast_trigger};
    for (id, key, own_only) in [
        ("skchr_papyrs_2", "undying", false),
        ("skchr_thorn2_3", "thorn2:s3", true),
        ("skchr_tocka_1", "tocka:s1", false),
    ] {
        let CastTarget::Allies { without, without_own, .. } = cast_trigger(id).unwrap().unwrap().target
        else { panic!("{id}") };
        let mut marker = Buff::new_status_as("test:instance:2", key, serde_json::Value::Null);
        marker.source = Some(1);
        assert!(excludes_cast_target(&marker, 1, without, without_own));
        assert_eq!(excludes_cast_target(&marker, 0, without, without_own), !own_only);
        let other = Buff::new("tocka:s1:barrier:2", serde_json::Value::Null);
        assert!(!excludes_cast_target(&other, 1, without, without_own));
    }
}

pub(super) const ROWS: i32 = 19;
pub(super) const COLS: i32 = 21;
use simcore_model::colliders;

#[derive(Clone, Copy, Debug, Default)]
pub(super) enum TargetWait {
    #[default]
    Awake,
    Grid(u64),
    Patients(u64),
}

impl Battle {
    #[inline]
    pub(super) fn still_waiting(&self, i: usize) -> bool {
        let a = &self.actors[i];
        let same = match a.target_wait {
            TargetWait::Awake => return false,
            TargetWait::Grid(seen) => {
                self.registered_ally_targets.is_empty()
                    && self.buff_seq.unmoved(seen, self.buff_seq.revision())
            }
            TargetWait::Patients(seen) => self.buff_seq.unmoved(seen, self.patient_revision()),
        };
        same && !a.range_dirty
            && a.cooldown_elapsed()
            && a.attack_turn >= a.other_cd.wait.due
            && !a.windup_on
            && !a.cast_timed
            && a.cast_open.is_none()
            && !a.cast_live
            && !a.spell_pending
            && !a.in_skill_state()
            && a.attack_streak.is_none()
            && !a.cd_of_combat
            && a.held.is_empty()
            && !a.replacing
            && a.attack_action.is_none()
            && a.pursuit.is_none()
            && a.commit.is_empty()
    }

    fn patient_revision(&self) -> u64 {
        (hooks::Watch::ALLIES | hooks::Watch::HEALTH).count(&self.buff_seq)
    }

    pub(super) fn wait_for_patient(&mut self, i: usize) {
        let a = &self.actors[i];
        let c = a.op.as_ref().unwrap();
        if c.store_energy.is_some()
            || c.profile.stored_energy_cap != 0
            || c.skill.as_ref().is_some_and(|k| k.trigger_allies)
            || a.pursuit.is_some()
            || !self.heals(i)
        {
            return;
        }
        let element = c.profile.element_heal_ratio != 0.;
        if !self.deployed_units().any(|(_, t)| {
            (t.hp.get() < t.s.hp - 1e-6 || element && t.element_total() > 0.)
                && a.range_mask.contains_tile(t.tile())
        }) {
            self.actors[i].target_wait = TargetWait::Patients(self.patient_revision());
        }
    }
}

/// Only occupied tiles belong to the current snapshot. The same mask rules
/// out empty attack ranges without visiting every cell in the attack pattern.
#[derive(Debug)]
pub(super) struct TileIndex {
    occupied: RangeMask,
    cells: Vec<Vec<usize>>,
}

impl TileIndex {
    pub(super) fn new() -> Self {
        Self {
            occupied: RangeMask::default(),
            cells: vec![Vec::new(); ALL_TILES.len()],
        }
    }

    /// Visit occupied cells in the surrounding three-by-three square. At the edge, use the full search.
    pub(super) fn around(&self, (r, c): Tile) -> Option<impl Iterator<Item = usize> + '_> {
        if !(1..ROWS - 1).contains(&r) || !(1..COLS - 1).contains(&c) {
            return None;
        }
        const SQUARE: u64 = 7 | (7 << COLS) | (7 << (2 * COLS));
        let first = ((r - 1) * COLS + c - 1) as usize;
        let words = &self.occupied.0[first / 64..];
        let pair = u128::from(words[0]) | (u128::from(words.get(1).copied().unwrap_or(0)) << 64);
        let mut cells = (pair >> (first % 64)) as u64 & SQUARE;
        let keys = std::iter::from_fn(move || {
            if cells == 0 {
                return None;
            }
            let key = first + cells.trailing_zeros() as usize;
            cells &= cells - 1;
            Some(key)
        });
        Some(keys.flat_map(|key| self.cells[key].iter().copied()))
    }

    fn clear(&mut self) {
        self.occupied = RangeMask::default();
    }

    #[inline]
    fn insert(&mut self, k: u16, j: usize) {
        let members = &mut self.cells[k as usize];
        if self.occupied.insert(k) {
            members.clear();
        }
        members.push(j);
    }

    #[inline]
    fn get(&self, k: u16) -> &[usize] {
        if self.occupied.contains(k) {
            &self.cells[k as usize]
        } else {
            &[]
        }
    }
}

const ALL_TILES: [u16; (ROWS * COLS) as usize] = {
    let mut tiles = [0; (ROWS * COLS) as usize];
    let mut i = 0;
    while i < tiles.len() {
        tiles[i] = i as u16;
        i += 1;
    }
    tiles
};

/// Membership only. Target selection still walks the original ordered keys.
#[derive(Debug, Default, PartialEq)]
pub(super) struct RangeMask([u64; ALL_TILES.len().div_ceil(64)]);

impl RangeMask {
    #[inline]
    fn overlaps(&self, other: &Self) -> bool {
        self.0.iter().zip(&other.0).any(|(a, b)| a & b != 0)
    }

    pub(super) fn insert_tile(&mut self, tile: Tile) {
        if Grid::on_stage(tile) {
            self.insert((tile.0 * COLS + tile.1) as u16);
        }
    }

    pub(super) fn contains_tile(&self, tile: Tile) -> bool {
        Grid::on_stage(tile) && self.contains((tile.0 * COLS + tile.1) as u16)
    }

    #[inline]
    fn insert(&mut self, key: u16) -> bool {
        let word = &mut self.0[usize::from(key) / 64];
        let bit = 1_u64 << (key % 64);
        let new = *word & bit == 0;
        *word |= bit;
        new
    }

    #[inline]
    fn contains(&self, key: u16) -> bool {
        self.0[usize::from(key) / 64] & (1_u64 << (key % 64)) != 0
    }
}

/// Reuse the exact cells inserted into the collider buckets. Enemies with larger
#[derive(Debug, Default, PartialEq)]
pub(super) struct IndexedBody {
    keys: [u16; 4],
    len: usize,
    /// Tells apart the footprints of more tiles than `keys` holds.
    digest: u64,
    root: Option<u16>,
    hidden: bool,
    circle: bool,
}

impl IndexedBody {
    /// A circle wholly inside its root cell.
    fn only(&self, root: Option<u16>) -> bool {
        self.circle && !self.hidden && self.len == 1 && self.root == root && root == Some(self.keys[0])
    }

    fn record(&mut self, key: u16) {
        if let Some(slot) = self.keys.get_mut(self.len) {
            *slot = key;
        }
        self.digest = self.digest.wrapping_mul(1021).wrapping_add(u64::from(key) + 1);
        self.len += 1;
    }
}

/// Orders by `a - b`. A zero or NaN difference counts as equal, so the next criterion decides.
pub(super) fn diff(a: f64, b: f64) -> Ordering {
    let d = a - b;
    if d < 0. {
        Ordering::Less
    } else if d > 0. {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

#[derive(Debug)]
struct ExtraSkillRange(Vec<u16>);

#[derive(Debug)]
struct TriggerAreas {
    sources: fn(&Battle, usize) -> Vec<usize>,
    can_hit_fly: bool,
    grid: Option<&'static [[i32; 2]]>,
    /// A summon's area can extend its owner's trigger coverage.
    /// Ordinary attack range checks exclude that extension.
    summon_rule: bool,
}

#[derive(Debug)]
struct DynamicSkillGrid(fn(&Battle, usize) -> Range);

impl Actor {
    /// One tile along the actor's current facing.
    pub fn front_tile(&self) -> Tile {
        let (row, col) = self.tile();
        let (dr, dc) = rotate_offset((0, 1), &self.dir);
        (row + dr, col + dc)
    }

    pub(super) fn skill_trigger<'a>(
        &'a self,
        skill: &'a SkillContent,
    ) -> (SkillTrigger, Option<&'a Range>) {
        self.trigger_override
            .as_deref()
            .map_or((skill.rule, skill.trigger_range.as_ref()), |state| {
                (state.0, state.1.as_ref())
            })
    }
}

/// Target filter of one attack profile.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Aim {
    pub can_hit_fly: bool,
    pub hit_sleep: bool,
    pub ground_only: bool,
    pub skip_bound: bool,
    pub skip_buff: Option<&'static str>,
    /// Enemies with this buff are taken although they are untargetable.
    pub take_buff: Option<&'static str>,
    pub coverage: TileCoverage,
}

/// Choose attack collider overlap or occupied tiles (including a large enemy's body).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RadiusOrder {
    /// Direct target selection: distance, then hatred.
    Nearest,
    /// Area targets, including sleeping enemies, by distance.
    Center,
}

/// How a heal selector orders its patients. Priority weight is compared exactly, then floor(weight /
/// gap), then creation order. Taunt plays no part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealFilter {
    /// The lowest HP ratio, in steps of 0.001.
    HpRatio,
    /// Lowest HP ratio, compared exactly; an equal ratio goes to the ally with the heaviest
    /// single-element injury.
    HpRatioThenElement,
    /// The heaviest single-element injury first, then the lowest HP ratio in steps of 0.001.
    ElementThenHpRatio,
    /// Lowest HP ratio, compared exactly, then the most recently deployed.
    HpRatioNewestFirst,
    /// The exact HP ratio, then the most hated.
    HpRatioThenHated,
    /// Flying allies first, then the lowest HP ratio in steps of 0.1.
    FlyFirst,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TileCoverage {
    #[default]
    Collider,
    Occupied,
}

/// Coordinates for one enemy lookup. Field tiles are clipped to the active rectangle.
pub enum EnemyTiles<'a> {
    Field(&'a [Tile]),
    RangeKeys(&'a [u16]),
    Relative {
        origin: Tile,
        facing: &'a str,
        grid: &'a [[i32; 2]],
    },
}

impl<'a, T: AsRef<[Tile]> + ?Sized> From<&'a T> for EnemyTiles<'a> {
    fn from(tiles: &'a T) -> Self {
        Self::Field(tiles.as_ref())
    }
}

/// Absolute tile keys of a facing-right grid: cells in listed order, then the forward extension per row in
/// first-seen row order, without duplicates.
pub(super) fn range_keys(grid: &[[i32; 2]], r: i32, c: i32, dir: &str, extend: i32) -> Vec<u16> {
    ordered_range(grid, r, c, dir, extend).0
}

fn ordered_range(
    grid: &[[i32; 2]],
    r: i32,
    c: i32,
    dir: &str,
    extend: i32,
) -> (Vec<u16>, RangeMask) {
    let mut keys = Vec::with_capacity(grid.len().min(ALL_TILES.len()));
    let mut mask = RangeMask::default();
    let mut add = |dr: i32, dc: i32| {
        let (ar, ac) = rotate_offset((dr, dc), dir);
        let (rr, cc) = (r + ar, c + ac);
        if !(0..ROWS).contains(&rr) || !(0..COLS).contains(&cc) {
            return;
        }
        let k = (rr * COLS + cc) as u16;
        if mask.insert(k) {
            keys.push(k);
        }
    };
    for &[dr, dc] in grid {
        add(dr, dc);
    }
    simcore_model::grid::forward_extension(grid, extend.min(COLS), add);
    (keys, mask)
}

/// Transform one world tile back into the facing-right grid and test its
/// membership. range_keys gives the tiles in traversal order.
fn grid_contains(grid: &[[i32; 2]], origin: Tile, dir: &str, (r, c): Tile) -> bool {
    if !(0..ROWS).contains(&r) || !(0..COLS).contains(&c) {
        return false;
    }
    let inverse = match dir {
        "UP" => "DOWN",
        "DOWN" => "UP",
        other => other,
    };
    let (dr, dc) = rotate_offset((r - origin.0, c - origin.1), inverse);
    grid.contains(&[dr, dc])
}

/// Tiles touched by an enemy collider at (x, y).
fn collider_keys(x: f64, y: f64, radius: f64) -> impl Iterator<Item = u16> {
    // At most two rows and two columns can meet a sub-tile diameter.
    assert!(
        (0.0..0.5).contains(&radius),
        "collider radius {radius} cannot use the four-cell index"
    );
    let rho2 = radius * radius;
    let r0 = crate::math::floor_to_i32(y - radius + 0.5 + 1e-9).max(0);
    let r1 = crate::math::ceil_to_i32(y + radius - 0.5 - 1e-9).min(ROWS - 1);
    let c0 = crate::math::floor_to_i32(x - radius + 0.5 + 1e-9).max(0);
    let c1 = crate::math::ceil_to_i32(x + radius - 0.5 - 1e-9).min(COLS - 1);
    let mut keys = [0; 4];
    let mut count = 0;
    for r in r0..=r1 {
        let rf = r as f64;
        let dy = if y < rf - 0.5 {
            rf - 0.5 - y
        } else if y > rf + 0.5 {
            y - rf - 0.5
        } else {
            0.
        };
        for c in c0..=c1 {
            let cf = c as f64;
            let dx = if x < cf - 0.5 {
                cf - 0.5 - x
            } else if x > cf + 0.5 {
                x - cf - 0.5
            } else {
                0.
            };
            if dx > 0. && dy > 0. && dx * dx + dy * dy >= rho2 {
                continue;
            }
            keys[count] = (r * COLS + c) as u16;
            count += 1;
        }
    }
    keys.into_iter().take(count)
}

impl Actor {
    pub fn stealthed(&self) -> bool {
        self.stealth_active()
    }

    /// An unblocked enemy is invisible while any
    /// stealth source is active and its recovery delay
    /// has elapsed. Blocking suppresses stealth.
    /// Reveal makes the unit visible to all target
    /// checks while leaving the underlying source in
    /// place, so stealth can resume when reveal expires.
    pub fn stealth_active(&self) -> bool {
        if !self.flag(Flag::Stealth) || self.blocker.is_some() || self.flag(Flag::Reveal) {
            return false;
        }
        if !self.flag(Flag::StealthOff) {
            return true;
        }
        self.buffs.iter().any(|b| {
            b.flags["stealth"] == true && {
                let off = format!("stealthOff:{}", b.key);
                !self.buffs.iter().any(|x| x.key == off)
            }
        })
    }

    /// Suppress each source in buff insertion order, preserving independent restoration delays.
    pub fn suppress_stealth_on_release(&mut self) {
        if !self.alive || !self.flag(Flag::Stealth) {
            return;
        }
        for i in 0..self.buffs.len() {
            let source = &self.buffs[i];
            if source.flags["stealth"] != true || source.stealth_restore <= 0. {
                continue;
            }
            let mut off = Buff::new(&format!("stealthOff:{}", source.key), Value::Null);
            off.flags = json!({"stealthOff":true});
            off.left = source.stealth_restore;
            self.put(off);
        }
    }

    pub fn healing_blocked(&self) -> bool {
        self.flag(Flag::NoHeal) || self.op.as_ref().is_some_and(|c| c.profile.no_heal)
    }

    pub fn hp_below(&self, ratio: f64) -> bool {
        self.hp_ratio() < ratio
    }

    pub fn elite_or_boss(&self) -> bool {
        self.is_boss()
            || self
                .enemy
                .as_ref()
                .is_some_and(|d| matches!(d.rank.as_str(), "ELITE" | "BOSS"))
    }

    pub fn aggro_order(&self) -> i64 {
        if self.aggro == 0 {
            i64::from(self.seq)
        } else {
            self.aggro
        }
    }

    /// An allied summon that behaves as an enemy unit: the bond summons 一个小节, 一个乐部 and 炎佑.
    pub fn enemy_class_ally(&self) -> bool {
        self.enemy.is_none()
            && self
                .unit_content()
                .is_some_and(|u| u.id.starts_with("enemy_"))
    }

    /// Taunt, then the order in which enemies sort allied candidates, larger first. Operators and tokens
    /// rank by creation time, newest first. Allied summons that are enemy units rank by minus their
    /// distance to the exit, never positive, so at equal taunt every operator and token ranks ahead of all
    /// of them.
    pub fn enemy_target_priority(&self) -> (f64, (bool, i64)) {
        let order = if self.enemy_class_ally() {
            // Fixed point with 32 fractional bits, converted from a 32-bit float.
            let distance = self.pursuit_distance() as f32;
            (false, -(distance * (1_u64 << 32) as f32) as i64)
        } else {
            (true, self.aggro_order())
        };
        (self.s.taunt, order)
    }

    pub fn is_isolated(&self) -> bool {
        self.flag(Flag::Isolated)
    }

    /// A unit the enemies' selectors can take: an operator or a summon on the player's side, devices and trap-or-item
    /// summons excepted. A skill that ignores `Flag::Untargetable` still asks for it. It never changes on the field.
    pub fn is_default_ally(&self) -> bool {
        !self.is_enemy() && !self.device && !self.trap_or_item
    }

    pub fn is_trap_or_item(&self) -> bool {
        self.trap_or_item
    }

    pub fn is_ally_aura_target(&self) -> bool {
        if !self.is_default_ally() || !self.alive || self.hidden {
            return false;
        }
        ![Flag::Stealth, Flag::Untargetable, Flag::Sleep, Flag::Invulnerable].into_iter().any(|f| self.flag(f))
    }

    pub(super) fn is_exposed_enemy(&self) -> bool {
        self.enemy.is_some() && self.alive && !self.hidden && !self.flag(Flag::Untargetable)
    }

    /// Area effects that require targetable enemies skip
    /// active stealth. A second active source preserves stealth
    /// while the first recovers. Reveal suppresses both.
    pub fn is_area_target(&self) -> bool {
        self.is_exposed_enemy() && !self.stealth_active()
    }

    /// Targeting requires a living enemy
    /// on the field that can be selected.
    /// Invulnerable, sleeping, untargetable
    /// and invisible enemies are excluded.
    /// Blocking suppresses stealth, and
    /// reveal exposes an otherwise hidden
    /// enemy. Bond effects, equipment and
    /// operator skills share this rule when
    /// they require a selectable target.
    pub fn is_selectable_foe(&self) -> bool {
        self.is_area_target() && !self.flag(Flag::Invulnerable) && !self.flag(Flag::Sleep)
    }

    fn hit_area(&self) -> Option<HitArea> {
        self.enemy_shape()
    }

    pub fn body_distance(&self, x: f64, y: f64) -> f64 {
        if let Some(area) = self.hit_area() {
            let [x0, x1, y0, y1] = area.bounds(self.x, self.y);
            hypot((x0 - x).max(x - x1).max(0.), (y0 - y).max(y - y1).max(0.))
        } else {
            hypot(self.x - x, self.y - y)
        }
    }

    fn trigger_box(&self) -> Option<HitArea> {
        let def = self.enemy_definition()?;
        def.hit_area.or(def.own_box)
    }

    fn trigger_radius(&self) -> f64 {
        if let Some(def) = self.enemy_definition() {
            def.trigger_radius
        } else if self.enemy_class_ally() {
            colliders::enemy_radius(&self.unit_content().unwrap().id)
        } else {
            colliders::ALLY
        }
    }

    /// Whether a circle overlaps the target's body.
    pub fn overlaps_circle(&self, x: f64, y: f64, radius: f64) -> bool {
        if radius < 0. {
            return false;
        }
        let (dx, dy, reach) = if let Some(area) = self.trigger_box() {
            let [x0, x1, y0, y1] = area.bounds(self.x, self.y);
            (
                (x0 - x).max(x - x1).max(0.),
                (y0 - y).max(y - y1).max(0.),
                radius,
            )
        } else {
            (self.x - x, self.y - y, radius + self.trigger_radius())
        };
        dx * dx + dy * dy <= reach * reach + 1e-9
    }

    /// Whether an axis-aligned box, given by its half extents, overlaps the body. A circle touching
    /// a corner uses its distance to the corner.
    pub fn overlaps_box(&self, x: f64, y: f64, half_w: f64, half_h: f64) -> bool {
        if let Some(area) = self.trigger_box() {
            let [x0, x1, y0, y1] = area.bounds(self.x, self.y);
            return x0 <= x + half_w && x1 >= x - half_w && y0 <= y + half_h && y1 >= y - half_h;
        }
        let dx = ((self.x - x).abs() - half_w).max(0.);
        let dy = ((self.y - y).abs() - half_h).max(0.);
        let r = self.trigger_radius();
        dx * dx + dy * dy <= r * r + 1e-9
    }

    /// A convex polygon range, its corners given in order. A box trigger is tested against
    /// the polygon's bounds.
    pub fn overlaps_polygon(&self, corners: &[(f64, f64)]) -> bool {
        let Some(&(mut x0, mut y0)) = corners.first() else {
            return false;
        };
        if self.trigger_box().is_some() {
            let (mut x1, mut y1) = (x0, y0);
            for &(x, y) in corners {
                (x0, y0) = (x0.min(x), y0.min(y));
                (x1, y1) = (x1.max(x), y1.max(y));
            }
            return self.overlaps_box((x0 + x1) / 2., (y0 + y1) / 2., (x1 - x0) / 2., (y1 - y0) / 2.);
        }
        let r = self.trigger_radius();
        let (mut left, mut right) = (false, false);
        for (n, &(ax, ay)) in corners.iter().enumerate() {
            let (bx, by) = corners[(n + 1) % corners.len()];
            let (ex, ey) = (bx - ax, by - ay);
            let (px, py) = (self.x - ax, self.y - ay);
            let along = ((px * ex + py * ey) / (ex * ex + ey * ey).max(1e-12)).clamp(0., 1.);
            let (dx, dy) = (px - ex * along, py - ey * along);
            if dx * dx + dy * dy <= r * r + 1e-9 {
                return true;
            }
            let side = ex * py - ey * px;
            left |= side > 0.;
            right |= side < 0.;
        }
        left != right
    }

    /// Measures the unit's centre, even for one with a rectangular body.
    pub fn centre_in_circle(&self, x: f64, y: f64, radius: f64) -> bool {
        let (dx, dy) = (self.x - x, self.y - y);
        radius >= 0. && dx * dx + dy * dy <= radius * radius + 1e-9
    }

    /// Centre tile for ordinary actors, footprint for a rectangular body.
    pub fn body_tiles(&self) -> impl Iterator<Item = Tile> {
        let area = self.hit_area();
        let point = || {
            let r = simcore_model::math::round_half_even(self.y) as i32;
            let c = simcore_model::math::round_half_even(self.x) as i32;
            ((0..ROWS).contains(&r) && (0..COLS).contains(&c)).then_some((r, c))
        };
        area.into_iter()
            .flat_map(move |a| a.keys(self.x, self.y, ROWS, COLS))
            .map(|key| (i32::from(key) / COLS, i32::from(key) % COLS))
            .chain(area.is_none().then(point).flatten())
    }

    pub fn body_on_attack_line(&self, main: Tile, facing: &str) -> bool {
        let horizontal = matches!(facing, "RIGHT" | "LEFT");
        let on_line = |(r, c): Tile| if horizontal { r == main.0 } else { c == main.1 };
        if self.hit_area().is_some() {
            self.body_tiles().any(on_line)
        } else {
            on_line(self.tile())
        }
    }

    pub fn body_tile_reach(&self, tile: Tile) -> i32 {
        self.body_tile_reach_at(tile, self.position())
    }

    /// Live geometry, without the visibility checks or snapshot of an indexed enemy search.
    pub fn overlaps_tiles(&self, tiles: &[Tile], coverage: TileCoverage) -> bool {
        match coverage {
            TileCoverage::Occupied => tiles.iter().any(|&tile| self.body_tile_reach(tile) == 0),
            TileCoverage::Collider => self
                .range_tiles(self.x, self.y)
                .map(i32::from)
                .any(|key| tiles.contains(&(key / COLS, key % COLS))),
        }
    }

    fn body_tile_reach_at(&self, (r, c): Tile, (x, y): (f64, f64)) -> i32 {
        let reach = |rr: i32, cc: i32| (rr - r).abs().max((cc - c).abs());
        if let Some(area) = self.hit_area() {
            area.keys(x, y, ROWS, COLS)
                .map(i32::from)
                .map(|k| reach(k / COLS, k % COLS))
                .min()
                .unwrap_or(i32::MAX)
        } else {
            reach(crate::math::round_even_to_i32(y), crate::math::round_even_to_i32(x))
        }
    }

    pub(super) fn grid_root(&self) -> Tile {
        (
            crate::math::round_even_to_i32(self.y),
            crate::math::round_even_to_i32(self.x),
        )
    }

    /// Explicit skill grids check the root first, then the footprint anchored
    /// to that tile. Sub-tile movement only changes the continuous collider.
    fn grid_tiles(&self) -> impl Iterator<Item = u16> {
        let (r, c) = self.grid_root();
        let root =
            ((0..ROWS).contains(&r) && (0..COLS).contains(&c)).then(|| (r * COLS + c) as u16);
        root.into_iter().chain(
            self.hit_area()
                .into_iter()
                .flat_map(move |area| area.keys(f64::from(c), f64::from(r), ROWS, COLS))
                .filter(move |key| Some(*key) != root),
        )
    }

    fn range_tiles(&self, x: f64, y: f64) -> impl Iterator<Item = u16> {
        let area = self.trigger_box();
        area.into_iter()
            .flat_map(move |a| a.keys(x, y, ROWS, COLS))
            .chain(
                area.is_none()
                    .then(|| collider_keys(x, y, self.trigger_radius()))
                    .into_iter()
                    .flatten(),
            )
    }

    #[inline]
    fn body_touches(&self, mut contains: impl FnMut(u16) -> bool) -> bool {
        if !self.is_enemy() {
            let (r, c) = self.tile();
            return (0..ROWS).contains(&r)
                && (0..COLS).contains(&c)
                && contains((r * COLS + c) as u16);
        }
        if self.registered() && !self.dirty && self.indexed.is_some() && self.buff_seq.may_skip()
            && let Some(keys) = self.indexed_body.keys.get(..self.indexed_body.len)
        {
            return keys.iter().copied().any(contains);
        }
        self.range_tiles(self.x, self.y).any(contains)
    }
}

#[derive(Debug)]
struct BaseAttackRange(Option<Cow<'static, [[i32; 2]]>>);

#[derive(Debug, Default)]
struct ExtraRange(Vec<Tile>);
#[derive(Debug, Default)]
struct ReachedTargets(Vec<usize>);

impl Battle {
    // Refresh attack range after a change of facing.
    pub fn face_direction(&mut self, i: usize, dir: &str) {
        let a = &mut self.actors[i];
        if a.dir != dir {
            a.fields.dir = dir.to_owned();
            if a.alive {
                self.refresh_range(i);
            }
        }
    }

    /// Replace the active and base range tiles of a hovering ally with a circle around it.
    pub fn set_radius_range(&mut self, unit: usize, radius: f64) {
        let a = &mut self.actors[unit];
        a.range_keys.clear();
        a.range_mask = RangeMask::default();
        for r in
            (crate::math::floor_to_i32(a.y - radius)).max(0)..=(crate::math::ceil_to_i32(a.y + radius)).min(ROWS - 1)
        {
            for c in (crate::math::floor_to_i32(a.x - radius)).max(0)
                ..=(crate::math::ceil_to_i32(a.x + radius)).min(COLS - 1)
            {
                if hypot(f64::from(c) - a.x, f64::from(r) - a.y) <= radius + 1e-9 {
                    let key = (r * COLS + c) as u16;
                    a.range_mask.insert(key);
                    a.range_keys.push(key);
                }
            }
        }
        a.base_keys.clone_from(&a.range_keys);
        a.buff_seq.bump(false);
    }

    // A trigger area uses the ally's attack range or its own tile pattern.
    pub fn set_skill_trigger_areas(
        &mut self,
        owner: usize,
        sources: fn(&Battle, usize) -> Vec<usize>,
        can_hit_fly: bool,
        grid: Option<&'static [[i32; 2]]>,
    ) {
        self.actors[owner].fields.content.insert(TriggerAreas {
            sources,
            can_hit_fly,
            grid,
            summon_rule: false,
        });
    }
    /// Mark this area as belonging to a summon for checks that exclude summon coverage.
    pub fn set_summon_trigger_areas(
        &mut self,
        owner: usize,
        sources: fn(&Battle, usize) -> Vec<usize>,
        can_hit_fly: bool,
        grid: Option<&'static [[i32; 2]]>,
    ) {
        self.actors[owner].fields.content.insert(TriggerAreas {
            sources,
            can_hit_fly,
            grid,
            summon_rule: true,
        });
    }

    /// A terrain-dependent relative grid for the current skill.
    pub fn set_dynamic_skill_grid(&mut self, unit: usize, grid: fn(&Battle, usize) -> Range) {
        self.actors[unit]
            .fields
            .content
            .insert(DynamicSkillGrid(grid));
    }

    // Check the additional skill trigger conditions.
    fn extra_trigger_satisfied(&self, i: usize, skill: &SkillContent) -> bool {
        self.extra_trigger_satisfied_with(i, skill, true)
    }
    fn extra_trigger_satisfied_with(
        &self,
        i: usize,
        skill: &SkillContent,
        summon_areas: bool,
    ) -> bool {
        let a = &self.actors[i];
        if skill.trigger_flying_in_skill_range
            && let Some(grid) = skill.range.as_deref()
        {
            let (r, c) = a.tile();
            let keys = range_keys(grid, r, c, &a.dir, Self::extend_now(a).1);
            let aim = Aim {
                can_hit_fly: true,
                ..Default::default()
            };
            if self.has_target_in_keys(&keys, aim)
                || (self.skill_can_target_registered_ally(i, skill)
                    && !self.ally_targets_in_keys(i, &keys).is_empty())
            {
                return true;
            }
        }
        if let Some(grid) = a.content.get::<DynamicSkillGrid>() {
            let base_aim = self.base_aim(i);
            let (r, c) = a.tile();
            let keys = range_keys(&(grid.0)(self, i), r, c, &a.dir, Self::extend_now(a).1);
            // The automatic strategy considers the larger grid only for a strict superset.
            if base_aim.coverage == TileCoverage::Occupied
                || (keys.len() > a.base_keys.len()
                    && a.base_keys.iter().all(|tile| keys.contains(tile)))
            {
                let aim = Aim {
                    can_hit_fly: base_aim.coverage == TileCoverage::Occupied
                        || skill.attack.can_hit_fly.unwrap_or(base_aim.can_hit_fly),
                    coverage: base_aim.coverage,
                    ..Default::default()
                };
                if self.has_target_in_keys(&keys, aim)
                    || (self.skill_can_target_registered_ally(i, skill)
                        && !self.ally_targets_in_keys(i, &keys).is_empty())
                {
                    return true;
                }
            }
        }
        self.actors[i]
            .content
            .get::<TriggerAreas>()
            .is_some_and(|area| {
                (summon_areas || !area.summon_rule)
                    && (area.sources)(self, i).into_iter().any(|j| {
                        let a = &self.actors[j];
                        if !a.alive || a.hidden {
                            return false;
                        }
                        let keys;
                        let range = if let Some(grid) = area.grid {
                            let (r, c) = a.tile();
                            keys = range_keys(grid, r, c, &a.dir, 0);
                            &keys
                        } else {
                            &a.range_keys
                        };
                        let aim = Aim {
                            can_hit_fly: area.can_hit_fly,
                            ..Default::default()
                        };
                        self.has_target_in_keys(range, aim)
                            || (self.skill_can_target_registered_ally(i, skill)
                                && !self.ally_targets_in_keys(i, range).is_empty())
                    })
            })
    }

    /// A temporary base grid affects both the attack and skill triggers that use the attack range.
    pub fn set_base_attack_range(&mut self, unit: usize, grid: Option<&'static [[i32; 2]]>) {
        self.replace_base_attack_grid(unit, grid.map(Cow::Borrowed));
    }

    /// A live, redirected range replaces the operator's base grid.
    pub fn set_base_attack_grid(&mut self, unit: usize, grid: Range) {
        self.replace_base_attack_grid(unit, Some(Cow::Owned(grid)));
    }

    fn replace_base_attack_grid(&mut self, unit: usize, grid: Option<Cow<'static, [[i32; 2]]>>) {
        let actor = &mut self.actors[unit];
        if actor
            .content
            .get::<BaseAttackRange>()
            .and_then(|value| value.0.as_deref())
            != grid.as_deref()
        {
            actor.fields.content.insert(BaseAttackRange(grid));
            self.refresh_range(unit);
        }
    }

    pub fn owned_summon_blocked(&self, owner: usize) -> Vec<usize> {
        let actor = &self.actors[owner];
        if !actor.alive || actor.hidden {
            return Vec::new();
        }
        self.field_foes()
            .filter(|(_, enemy)| {
                enemy.blocker.is_some_and(|k| {
                    let summon = &self.actors[k];
                    summon.alive && !summon.hidden && summon.summon_owner() == Some(owner)
                })
            })
            .map(|(j, _)| j)
            .collect()
    }

    /// Include enemies blocked by allies wherever they stand.
    pub fn set_reached_targets(&mut self, unit: usize, targets: Vec<usize>) {
        let mut tiles: Vec<_> = targets
            .iter()
            .map(|&j| {
                let e = &self.actors[j];
                (crate::math::floor_to_i32(e.y + 0.5), crate::math::floor_to_i32(e.x + 0.5))
            })
            .collect();
        tiles.sort_unstable();
        tiles.dedup();
        self.actors[unit].fields.content.insert(ReachedTargets(targets));
        self.set_extra_range(unit, tiles);
    }

    pub fn set_extra_range(&mut self, unit: usize, tiles: Vec<Tile>) {
        let keys = &mut self.actors[unit]
            .fields
            .content
            .get_or_default::<ExtraRange>()
            .0;
        if *keys != tiles {
            *keys = tiles;
            self.refresh_range(unit);
        }
    }

    /// Whether content has supplied any extra attack tiles.
    pub fn has_extra_range(&self, unit: usize) -> bool {
        self.actors[unit]
            .content
            .get::<ExtraRange>()
            .is_some_and(|range| !range.0.is_empty())
    }

    pub fn range_tiles_of(&self, i: usize) -> impl Iterator<Item = Tile> + '_ {
        self.actors[i]
            .range_keys
            .iter()
            .map(|&k| (i32::from(k) / COLS, i32::from(k) % COLS))
    }

    /// The unit's current base grid before skill targeting or range extension.
    pub fn unextended_attack_grid(&self, i: usize) -> &[[i32; 2]] {
        let actor = &self.actors[i];
        actor
            .content
            .get::<BaseAttackRange>()
            .and_then(|override_| override_.0.as_deref())
            .unwrap_or_else(|| {
                actor
                    .op
                    .as_ref()
                    .map_or(&[[0, 0]], |op| op.range.as_slice())
            })
    }

    pub fn base_range_tiles_of(&self, i: usize) -> impl Iterator<Item = Tile> + '_ {
        self.actors[i]
            .base_keys
            .iter()
            .map(|&k| (i32::from(k) / COLS, i32::from(k) % COLS))
    }

    pub fn in_current_range(&self, i: usize, j: usize) -> bool {
        self.body_in_current_range(i, j)
    }

    /// Allies whose centre tile is in the unit's range, in field order. Isolated allies are left out.
    pub fn allies_in_grid(&self, source: usize) -> Vec<usize> {
        let keys = &self.actors[source].range_keys;
        self.deployed_units()
            .filter_map(|(i, a)| {
                let (r, c) = a.tile();
                (!a.hidden
                    && keys.contains(&((r * COLS + c) as u16))
                    && (i == source || !a.is_isolated()))
                .then_some(i)
            })
            .collect()
    }

    /// Whether `target` is in the 攻击范围 of a garrison aura on `source`, which takes no range extension and no extra
    /// tiles. A trait with `at_root` keeps the unit's default range; any other takes the skill's own range, if it has
    /// one, while the skill is on.
    pub fn in_garrison_range(&self, source: usize, target: usize, at_root: bool) -> bool {
        let a = &self.actors[source];
        let skill = a.op.as_ref().and_then(|c| c.skill.as_ref()).filter(|_| a.active && !at_root);
        let grid = skill.and_then(|k| k.mode_range.as_deref());
        self.inside_range(source, target, grid.unwrap_or_else(|| self.unextended_attack_grid(source)))
    }

    pub fn inside_range(&self, source: usize, target: usize, grid: &[[i32; 2]]) -> bool {
        let t = &self.actors[target];
        self.in_grid_at(source, grid, (t.x, t.y), t)
    }

    /// Absolute tiles of a fixed grid, before terrain and any range extensions.
    pub fn tiles_in_grid(&self, source: usize, grid: &[[i32; 2]]) -> impl Iterator<Item = Tile> {
        let a = &self.actors[source];
        let (r, c) = a.tile();
        range_keys(grid, r, c, &a.dir, 0)
            .into_iter()
            .map(|k| (i32::from(k) / COLS, i32::from(k) % COLS))
    }
    pub(super) fn in_grid_at(
        &self,
        source: usize,
        grid: &[[i32; 2]],
        (x, y): (f64, f64),
        target: &Actor,
    ) -> bool {
        let a = &self.actors[source];
        let origin = a.tile();
        let contains = |tile| grid_contains(grid, origin, &a.dir, tile);
        if target.enemy.is_some() {
            return target
                .range_tiles(x, y)
                .any(|k| contains((i32::from(k) / COLS, i32::from(k) % COLS)));
        }
        contains((crate::math::floor_to_i32(y + 0.5), crate::math::floor_to_i32(x + 0.5)))
    }
    pub fn unit_range(&self, i: usize) -> std::borrow::Cow<'_, [[i32; 2]]> {
        let a = &self.actors[i];
        let c = a.op.as_ref().unwrap();
        let sk = c.skill.as_ref().filter(|_| a.active);
        let range = sk
            .and_then(|k| k.range.as_deref())
            .unwrap_or_else(|| self.unextended_attack_grid(i));
        let added = if sk.is_some_and(|k| k.no_range_extend) {
            0
        } else {
            a.add(Attr::RangeExtend).round().max(0.) as i32
        };
        let extension = (added + sk.and_then(|k| k.range_extend).unwrap_or(0)).min(COLS);
        Self::extended_grid(range, extension)
    }

    fn extended_grid(range: &[[i32; 2]], extension: i32) -> Cow<'_, [[i32; 2]]> {
        if extension == 0 {
            return std::borrow::Cow::Borrowed(range);
        }
        let mut extended = range.to_vec();
        simcore_model::grid::forward_extension(range, extension, |r, c| extended.push([r, c]));
        std::borrow::Cow::Owned(extended)
    }

    // ---- range keys (cached on the unit; rebuilt when its range changes) ----

    fn extend_now(a: &Actor) -> (i32, i32) {
        let live = (a.add(Attr::RangeExtend) + 0.5).floor().max(0.) as i32;
        let perm = a.attrs.permanent_range;
        (live, (perm + 0.5).floor().max(0.) as i32)
    }
    pub(super) fn refresh_range(&mut self, i: usize) {
        // Read the current unit state before rebuilding its attack tiles.
        let a = &self.actors[i];
        let Some(c) = a.op.as_ref() else { return };
        let sk = c.skill.as_ref().filter(|_| a.active);
        let base_grid = self.unextended_attack_grid(i);
        let dynamic = sk
            .and_then(|_| a.content.get::<DynamicSkillGrid>())
            .map(|grid| (grid.0)(self, i));
        let grid = dynamic
            .as_deref()
            .or_else(|| sk.and_then(|k| k.range.as_deref()))
            .unwrap_or(base_grid);
        let (live, base) = Self::extend_now(a);
        let ext = if sk.is_some_and(|k| k.no_range_extend) {
            0
        } else {
            live
        } + sk.and_then(|k| k.range_extend).unwrap_or(0);
        let (r, col) = a.tile();
        let (mut keys, mut mask) = ordered_range(grid, r, col, &a.dir, ext);
        if let Some(extra) = a.content.get::<ExtraRange>() {
            for &(r, c) in &extra.0 {
                let key = (r * COLS + c) as u16;
                if (0..ROWS).contains(&r) && (0..COLS).contains(&c) && mask.insert(key) {
                    keys.push(key);
                }
            }
        }
        let base_keys = range_keys(base_grid, r, col, &a.dir, base);
        let a = &mut self.actors[i];
        if a.range_mask != mask {
            a.buff_seq.bump(false);
        }
        a.range_keys = keys;
        a.range_mask = mask;
        a.base_keys = base_keys;
        a.seen_extend = Some((live, base));
        a.range_dirty = false;
    }
    /// Extra attack and skill-trigger tiles are absolute, outside the base range.
    pub fn set_skill_range_targets(&mut self, i: usize, targets: &[usize]) {
        let mut keys = Vec::new();
        for &j in targets {
            let enemy = &self.actors[j];
            let area = enemy.hit_area();
            let (r, c) = (
                crate::math::round_even_to_i32(enemy.y),
                crate::math::round_even_to_i32(enemy.x),
            );
            let center = (0..ROWS).contains(&r) && (0..COLS).contains(&c);
            let tiles = area
                .into_iter()
                .flat_map(|a| a.keys(enemy.x, enemy.y, ROWS, COLS))
                .chain((area.is_none() && center).then_some((r * COLS + c) as u16));
            for key in tiles {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        let a = &mut self.actors[i];
        if a.content
            .get::<ExtraSkillRange>()
            .map_or(&[][..], |r| r.0.as_slice())
            != keys
        {
            let tiles = keys
                .iter()
                .map(|&key| (i32::from(key) / COLS, i32::from(key) % COLS))
                .collect();
            a.fields.content.insert(ExtraSkillRange(keys));
            self.set_extra_range(i, tiles);
        }
    }

    pub(super) fn sync_range(&mut self, i: usize) {
        let a = &mut self.actors[i];
        // Only recomputing the modifiers can change the effective extension.
        if !a.range_dirty {
            return;
        }
        a.range_dirty = false;
        if a.seen_extend
            .is_some_and(|seen| seen != Self::extend_now(a))
        {
            self.refresh_range(i);
        }
    }

    /// Geometric range query in actor insertion order, including devices and unselectable units.
    /// An omitted side selects the opposite side. Tile rules use half-even position rounding.
    pub fn side_units_in_grid(
        &self,
        source: usize,
        grid: Option<&[[i32; 2]]>,
        enemy_side: Option<bool>,
        extend: i32,
        tile_rule: bool,
    ) -> Vec<usize> {
        let actor = &self.actors[source];
        let (r, c) = (
            crate::math::floor_to_i32(actor.y + 0.5),
            crate::math::floor_to_i32(actor.x + 0.5),
        );
        let grid = grid
            .or_else(|| actor.op.as_ref().map(|op| op.range.as_slice()))
            .unwrap_or(&[[0, 0]]);
        let keys = range_keys(grid, r, c, &actor.dir, extend);
        let enemy_side = enemy_side.unwrap_or(!actor.is_enemy());
        self.frame_order
            .iter()
            .map(|&i| (i, &self.actors[i]))
            .filter(|&(_, unit)| {
                if !unit.alive || unit.hidden || unit.is_enemy() != enemy_side {
                    return false;
                }
                if enemy_side && (!tile_rule || unit.hit_area().is_some()) {
                    return unit.range_tiles(unit.x, unit.y).any(|k| keys.contains(&k));
                }
                let (r, c) = (
                    crate::math::round_even_to_i32(unit.y),
                    crate::math::round_even_to_i32(unit.x),
                );
                (0..ROWS).contains(&r)
                    && (0..COLS).contains(&c)
                    && keys.contains(&((r * COLS + c) as u16))
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// Live arena entries in encounter order, including hidden enemies. This is
    /// independent of the tile snapshot and includes spawns between two rebuilds.
    #[inline]
    pub fn field_foes(&self) -> impl DoubleEndedIterator<Item = (usize, &Actor)> {
        self.frame_order[self.n_ops..]
            .iter()
            .copied()
            .filter_map(|j| {
                let a = &self.actors[j];
                (a.is_enemy() && a.alive).then_some((j, a))
            })
    }
}

impl Shared {
    fn update_footprints(&self, actors: &mut [Actor], order: &mut Vec<usize>, n_ops: usize) -> bool {
        let mut pending = self.pending_index.borrow_mut();
        if !self.may_skip() {
            pending.clear();
            pending.extend_from_slice(&order[n_ops..]);
        }
        let mut changed = false;
        let mut retire = false;
        for i in pending.drain(..) {
            let actor = &mut actors[i];
            actor.fields.presence.indexed();
            if !actor.alive {
                retire = true;
            }
            if !actor.is_enemy() {
                continue;
            }
            actor.indexed = (actor.alive && !actor.hidden).then(|| actor.position());
            if !actor.alive {
                actor.enemy_list_exit = None;
                changed = true;
                continue;
            }
            let (r, c) = actor.grid_root();
            let root = ((0..ROWS).contains(&r) && (0..COLS).contains(&c)).then(|| (r * COLS + c) as u16);
            // A circular trigger wholly inside its root cell has identical
            // physics and grid footprints. Near a boundary use exact overlap.
            let margin = 0.5 - actor.trigger_radius();
            let circle = actor.trigger_box().is_none();
            let inside = circle
                && (actor.x - f64::from(c)).abs() < margin
                && (actor.y - f64::from(r)).abs() < margin;
            let last = &actor.indexed_body;
            if circle {
                actor.fields.presence.cache_bounds(c, r, margin);
            }
            if inside && !actor.hidden && root.is_some() && last.only(root) && self.may_skip() {
                continue;
            }
            let mut body = IndexedBody { root, hidden: actor.hidden, circle, ..IndexedBody::default() };
            if !actor.hidden {
                match root.filter(|_| inside) {
                    Some(root) => body.record(root),
                    None => actor.range_tiles(actor.x, actor.y).for_each(|k| body.record(k)),
                }
            }
            if body != actor.indexed_body {
                actor.indexed_body = body;
                changed = true;
            }
        }
        if retire {
            order.retain(|&i| i < n_ops || actors[i].alive);
        }
        if changed {
            self.bump(true);
        }
        changed || !self.may_skip()
    }
}

impl Battle {
    pub(super) fn build_enemy_index(&mut self) {
        self.buff_seq.indexed.set(true);
        if !self.buff_seq.update_footprints(&mut self.actors, &mut self.frame_order, self.n_ops) {
            return;
        }
        self.buckets.clear();
        self.enemy_grid.clear();
        for &j in &self.frame_order[self.n_ops..] {
            let actor = &self.actors[j];
            if !actor.is_enemy() {
                continue;
            }
            let body = &actor.indexed_body;
            match body.root.filter(|_| body.circle) {
                Some(root) => self.enemy_grid.insert(root, j),
                None => actor.grid_tiles().for_each(|k| self.enemy_grid.insert(k, j)),
            }
            match body.keys.get(..body.len) {
                Some(keys) => keys.iter().for_each(|&k| self.buckets.insert(k, j)),
                None => actor.range_tiles(actor.x, actor.y).for_each(|k| self.buckets.insert(k, j)),
            }
        }
    }
    pub(super) fn index_enemy_grid(&mut self, j: usize) {
        for k in self.actors[j].grid_tiles() {
            self.enemy_grid.insert(k, j);
        }
    }

    /// Test current range against the target's body without attack eligibility filters.
    pub fn body_in_current_range(&self, source: usize, target: usize) -> bool {
        let mask = &self.actors[source].range_mask;
        self.actors[target].body_touches(|key| mask.contains(key))
    }
    /// Whether a unit's body touches any of the keys: an enemy by its collider, an ally by its tile.
    pub fn body_in_keys(&self, j: usize, keys: &[u16]) -> bool {
        self.actors[j].body_touches(|key| keys.contains(&key))
    }
    pub(super) fn can_target_enemy(&self, j: usize, aim: Aim) -> bool {
        let e = &self.actors[j];
        if !e.is_enemy() || !e.alive || e.hidden {
            return false;
        }
        let holds = |key: Option<&str>| key.is_some_and(|key| e.buffs.iter().any(|b| b.key == key));
        if (e.flag(Flag::Untargetable) && !holds(aim.take_buff))
            || e.flag(Flag::Invulnerable)
            || (e.flag(Flag::Sleep) && !aim.hit_sleep)
        {
            return false;
        }
        if e.stealthed() {
            return false;
        }
        if e.is_flying() && (!aim.can_hit_fly || aim.ground_only) {
            return false;
        }
        !(aim.skip_bound && e.flag(Flag::Bind)) && !holds(aim.skip_buff)
    }

    pub fn can_target_with_profile(&self, operator: usize, enemy: usize) -> bool {
        self.can_target_enemy(enemy, self.base_aim(operator))
    }

    /// All enemies whose collider touches the circle, sleepers and flyers included, in encounter order.
    pub fn foes_in_collider_radius(&self, point: (f64, f64), radius: f64) -> Vec<usize> {
        self.collider_targets(
            point,
            radius,
            Aim {
                can_hit_fly: true,
                hit_sleep: true,
                ..Aim::default()
            },
        )
    }

    pub(super) fn collider_targets(&self, (x, y): (f64, f64), radius: f64, aim: Aim) -> Vec<usize> {
        self.field_foes()
            .filter(|&(j, actor)| {
                actor.overlaps_circle(x, y, radius) && self.can_target_enemy(j, aim)
            })
            .map(|(j, _)| j)
            .collect()
    }

    pub fn ordered_overlapping_foes(
        &self,
        (x, y): (f64, f64),
        radius: f64,
        skip: &[usize],
        order: RadiusOrder,
    ) -> Vec<usize> {
        let aim = Aim {
            can_hit_fly: true,
            ..Default::default()
        };
        let mut hits: Vec<_> = self
            .field_foes()
            .filter(|&(j, actor)| {
                !skip.contains(&j)
                    && actor.overlaps_circle(x, y, radius)
                    && match order {
                        RadiusOrder::Nearest => self.can_target_enemy(j, aim),
                        RadiusOrder::Center => actor.is_area_target(),
                    }
            })
            .map(|(j, actor)| {
                let distance = (actor.x - x).powi(2) + (actor.y - y).powi(2);
                (j, distance, actor.seq)
            })
            .collect();
        hits.sort_by(|a, b| {
            // Use hatred to break exact distance ties.
            diff(a.1, b.1)
                .then_with(|| match order {
                    RadiusOrder::Nearest => diff(self.enemy_hatred(b.0), self.enemy_hatred(a.0)),
                    RadiusOrder::Center => Ordering::Equal,
                })
                .then(a.2.cmp(&b.2))
        });
        hits.into_iter().map(|(j, ..)| j).collect()
    }

    /// Enemies on the given tiles, in tile order and then arrival order.
    pub fn enemies_on_tiles<'a>(
        &self,
        tiles: impl Into<EnemyTiles<'a>>,
        coverage: TileCoverage,
        can_hit_fly: bool,
    ) -> Vec<usize> {
        let keys: Cow<'_, [u16]> = match tiles.into() {
            EnemyTiles::Field(tiles) => Cow::Owned(
                tiles
                    .iter()
                    .copied()
                    .filter(|&p| self.grid.inside(p))
                    .map(|(r, c)| (r * COLS + c) as u16)
                    .collect(),
            ),
            EnemyTiles::RangeKeys(keys) => Cow::Borrowed(keys),
            EnemyTiles::Relative {
                origin: (r, c),
                facing,
                grid,
            } => Cow::Owned(range_keys(grid, r, c, facing, 0)),
        };
        self.enemies_in_keys(
            &keys,
            Aim {
                can_hit_fly,
                coverage,
                ..Default::default()
            },
        )
    }

    pub(super) fn enemies_in_keys(&self, keys: &[u16], aim: Aim) -> Vec<usize> {
        self.indexed_enemies(keys, aim).collect()
    }

    /// Skill triggers use the first selectable enemy.
    fn has_target_in_keys(&self, keys: &[u16], aim: Aim) -> bool {
        self.indexed_enemies(keys, aim).next().is_some()
    }

    /// Retain tile order and the first occupied cell of each multi-tile actor.
    fn indexed_enemies(&self, keys: &[u16], aim: Aim) -> impl Iterator<Item = usize> {
        let mut seen = 0_u128;
        let mut extra = Vec::new();
        keys.iter()
            .flat_map(move |&k| self.buckets.get(k).iter().map(move |&j| (k, j)))
            .filter_map(move |(k, j)| {
                let actor = &self.actors[j];
                let multi = match aim.coverage {
                    TileCoverage::Collider => actor.indexed_body.len > 1,
                    TileCoverage::Occupied => {
                        let tile = (i32::from(k) / COLS, i32::from(k) % COLS);
                        if actor
                            .indexed
                            .is_none_or(|pos| actor.body_tile_reach_at(tile, pos) != 0)
                        {
                            return None;
                        }
                        actor.hit_area().is_some()
                    }
                };
                if multi {
                    if j < u128::BITS as usize {
                        let bit = 1_u128 << j;
                        if seen & bit != 0 {
                            return None;
                        }
                        seen |= bit;
                    } else {
                        if extra.contains(&j) {
                            return None;
                        }
                        extra.push(j);
                    }
                }
                self.can_target_enemy(j, aim).then_some(j)
            })
    }
    /// Enemies in attack range in tile and arrival order, before target sorting.
    pub fn unsorted_range_targets(&self, source: usize) -> Vec<usize> {
        self.enemies_in_keys(&self.actors[source].range_keys, self.base_aim(source))
    }

    fn blocked_first(&self, i: usize) -> bool {
        let a = &self.actors[i];
        attack_selectors::blocked_first(a.character_id().unwrap_or_default(), a.attack_mode)
    }

    // For units that attack blocked enemies first, those take the first slots in contact order.
    // Only the remaining targets in range are sorted by the target priority.
    fn attack_pool(&self, i: usize, aim: Aim, mut range: Vec<usize>) -> (Vec<usize>, usize) {
        let a = &self.actors[i];
        if !a.held.is_empty() {
            if self.blocked_first(i) {
                let mut held: Vec<_> = self.blocked_targets(i, aim).collect();
                let prefix = held.len();
                range.retain(|j| !held.contains(j));
                held.extend(range);
                return (held, prefix);
            }
        }
        (range, 0)
    }

    /// Candidates of the current Attack selector before its target limit.
    pub fn attack_candidates(&self, i: usize, priority: Option<TargetPriority>) -> Vec<usize> {
        let (mut candidates, prefix) =
            self.attack_pool(i, self.base_aim(i), self.unsorted_range_targets(i));
        self.sort_enemy_targets(i, &mut candidates[prefix..], priority);
        candidates
    }

    /// Targetable enemies in the current range in tile-index order.
    pub fn range_targets_in_index_order(&self, i: usize, ground_only: bool) -> Vec<usize> {
        self.range_enemies(i, ground_only).collect()
    }

    /// Count up to `needed` enemies inside the aura, including untargetable enemies.
    pub fn aura_has(&self, i: usize, grid: Option<&[[i32; 2]]>, ground_only: bool, needed: usize) -> bool {
        let a = &self.actors[i];
        let keys = match grid {
            Some(grid) => {
                let (r, c) = a.tile();
                Cow::Owned(range_keys(grid, r, c, &a.dir, 0))
            }
            None => Cow::Borrowed(&a.base_keys),
        };
        let touched = |&j: &usize| {
            let e = &self.actors[j];
            e.alive && !e.hidden && !(ground_only && e.is_flying()) && self.body_in_keys(j, &keys)
        };
        (self.n_ops..self.actors.len())
            .filter(|&j| self.actors[j].is_enemy())
            .filter(touched)
            .take(needed)
            .count()
            == needed
    }

    /// Kit check for a minimum crowd, independent of the unit's attack profile.
    pub fn range_has(&self, i: usize, ground_only: bool, needed: usize) -> bool {
        self.range_enemies(i, ground_only).take(needed).count() == needed
    }

    fn range_enemies(&self, i: usize, ground_only: bool) -> impl Iterator<Item = usize> {
        self.indexed_enemies(
            &self.actors[i].range_keys,
            Aim {
                can_hit_fly: !ground_only,
                ground_only,
                ..Default::default()
            },
        )
    }

    /// Targetable enemies on a grid relative to the unit (`None`: its current range), best targets first.
    pub fn current_range_targets(
        &self,
        i: usize,
        can_hit_fly: bool,
        ground_only: bool,
        priority: Option<TargetPriority>,
        limit: usize,
    ) -> Vec<usize> {
        let a = &self.actors[i];
        let mut list = self.enemies_in_keys(
            &a.range_keys,
            Aim {
                can_hit_fly,
                ground_only,
                ..Default::default()
            },
        );
        self.sort_enemy_targets(
            i,
            &mut list,
            priority.or_else(|| a.op.as_ref().and_then(|c| c.profile.priority)),
        );
        if limit > 0 {
            list.truncate(limit);
        }
        list
    }

    pub fn revealed_grid_targets(&self, i: usize, grid: &[[i32; 2]]) -> Vec<usize> {
        let mut targets = self.side_units_in_grid(i, Some(grid), Some(true), 0, false);
        targets.retain(|&j| {
            let a = &self.actors[j];
            a.is_exposed_enemy() && !a.flag(Flag::Invulnerable)
        });
        self.sort_enemy_targets(i, &mut targets, None);
        targets
    }

    /// Attack candidates before the range filter, including any reserved contacts.
    pub fn attack_range_candidates(&self, i: usize) -> Vec<usize> {
        self.attack_pool(i, self.base_aim(i), self.unsorted_range_targets(i))
            .0
    }

    pub fn grid_targets(&self, i: usize, grid: &[[i32; 2]], ground_only: bool) -> Vec<usize> {
        let mut list = self.grid_targets_unsorted(i, grid, ground_only);
        let priority = self.actors[i].op.as_ref().and_then(|c| c.profile.priority);
        self.sort_enemy_targets(i, &mut list, priority);
        list
    }

    /// Raw tile and encounter order for effects that do not sort by attack priority.
    pub fn grid_targets_unsorted(
        &self,
        i: usize,
        grid: &[[i32; 2]],
        ground_only: bool,
    ) -> Vec<usize> {
        self.enemies_in_grid_unsorted(
            i,
            Some(grid),
            Aim {
                can_hit_fly: !ground_only,
                ground_only,
                ..Default::default()
            },
        )
    }

    /// A grid anchored to a stored deployment tile and facing uses the permanent range bonus.
    pub fn anchored_range_keys(
        &self,
        source: usize,
        (row, col): Tile,
        facing: &str,
        grid: &[[i32; 2]],
    ) -> Vec<u16> {
        range_keys(
            grid,
            row,
            col,
            facing,
            Self::extend_now(&self.actors[source]).1,
        )
    }

    pub(super) fn enemies_in_grid(
        &self,
        i: usize,
        grid: Option<&[[i32; 2]]>,
        aim: Aim,
    ) -> Vec<usize> {
        let mut list = self.enemies_in_grid_unsorted(i, grid, aim);
        let priority = self.actors[i].op.as_ref().and_then(|c| c.profile.priority);
        self.sort_enemy_targets(i, &mut list, priority);
        list
    }

    fn enemies_in_grid_unsorted(
        &self,
        i: usize,
        grid: Option<&[[i32; 2]]>,
        aim: Aim,
    ) -> Vec<usize> {
        let a = &self.actors[i];
        let Some(grid) = grid else {
            return self.enemies_in_keys(&a.range_keys, aim);
        };
        let (r, c) = a.tile();
        self.enemies_in_keys(&range_keys(grid, r, c, &a.dir, 0), aim)
    }
    pub(super) fn any_enemy_in_keys(&self, keys: &[u16]) -> bool {
        keys.iter()
            .any(|&k| self.buckets.get(k).iter().any(|&j| self.actors[j].alive))
    }
    pub(super) fn combat_target(&self, i: usize) -> Option<usize> {
        self.actors[i].held.iter().copied().find(|&j| {
            let e = &self.actors[j];
            e.blocker == Some(i) && e.alive && !e.flag(Flag::Invulnerable) && !e.flag(Flag::Sleep)
        })
    }

    pub(super) fn blocked_targets(&self, i: usize, aim: Aim) -> impl Iterator<Item = usize> {
        self.actors[i]
            .held
            .iter()
            .copied()
            .filter(move |&j| self.actors[j].blocker == Some(i) && self.can_target_enemy(j, aim))
    }
    #[inline]
    pub fn needs_ally_heal(&self, healer: usize, target: usize) -> bool {
        let a = &self.actors[target];
        a.alive
            && !a.hidden
            && !a.device
            && !a.is_enemy()
            && a.hp.get() < a.s.hp - 1e-6
            && (target == healer
                || !((a.flag(Flag::NoHeal) && !a.heals_through(healer))
                    || a.op.as_ref().is_some_and(|c| c.profile.no_heal)))
            && (!a.heal_free_for(healer)
                // Lock targets before applying skill-start effects.
                || (target == healer && a.active && a.skill_tick == self.tick))
    }

    /// Register or unregister a unit that allies may attack. Registration order is kept.
    pub fn set_ally_target(&mut self, unit: usize, on: bool) {
        if self.actors[unit].is_enemy() {
            return;
        }
        let registered = &mut self.registered_ally_targets;
        if on {
            if !registered.contains(&unit) {
                registered.push(unit);
            }
        } else {
            registered.retain(|&target| target != unit);
        }
    }

    fn ally_targets(&self, source: usize, matches: impl Fn(&Actor) -> bool) -> Vec<usize> {
        if self.registered_ally_targets.contains(&source) {
            return Vec::new();
        }
        self.registered_ally_targets
            .iter()
            .copied()
            .filter(|&j| {
                let actor = &self.actors[j];
                actor.alive && !actor.hidden && matches(actor)
            })
            .collect()
    }

    pub(super) fn is_registered_ally_target(&self, target: usize) -> bool {
        self.registered_ally_targets.contains(&target)
    }

    pub fn ally_targets_in_keys(&self, source: usize, keys: &[u16]) -> Vec<usize> {
        self.ally_targets(source, |a| {
            let (r, c) = a.tile();
            (0..ROWS).contains(&r)
                && (0..COLS).contains(&c)
                && keys.contains(&((r * COLS + c) as u16))
        })
    }

    /// Query a fixed grid rotated about the attacker, without range extensions.
    pub fn ally_targets_in_grid(&self, source: usize, grid: &[[i32; 2]]) -> Vec<usize> {
        let actor = &self.actors[source];
        let (r, c) = actor.tile();
        self.ally_targets_in_keys(source, &range_keys(grid, r, c, &actor.dir, 0))
    }

    /// Registered allied targets in a physical projectile area.
    pub fn ally_targets_in_radius(
        &self,
        source: usize,
        (x, y): (f64, f64),
        radius: f64,
    ) -> Vec<usize> {
        self.ally_targets(source, |a| a.overlaps_circle(x, y, radius))
    }

    /// Non-isolated allies whose body overlaps the circle, in field order.
    pub fn allies_in_radius(&self, source: usize, (x, y): (f64, f64), radius: f64) -> Vec<usize> {
        self.deployed_units()
            .filter_map(|(j, a)| {
                (!a.hidden
                    && (j == source || !a.flag(Flag::Isolated))
                    && a.overlaps_circle(x, y, radius))
                .then_some(j)
            })
            .collect()
    }

    /// Enemies whose body overlaps the circle, with the same exposure and stealth rules as foes_in_radius.
    pub fn foes_overlapping_circle(&self, (x, y): (f64, f64), radius: f64) -> Vec<usize> {
        self.field_foes()
            .filter(|(_, a)| {
                a.is_exposed_enemy() && !a.stealthed() && a.overlaps_circle(x, y, radius)
            })
            .map(|(j, _)| j)
            .collect()
    }

    /// Exposed enemies by centre distance, in encounter order.
    pub fn centre_foes_in_radius(&self, (x, y): (f64, f64), radius: f64) -> Vec<usize> {
        self.field_foes()
            .filter_map(|(j, a)| {
                (a.is_exposed_enemy() && !a.stealthed() && a.centre_in_circle(x, y, radius))
                    .then_some(j)
            })
            .collect()
    }

    /// The injured ally with the lowest HP ratio in the unit's current range.
    pub fn lowest_hp_ally_in_range(&self, unit: usize) -> Option<usize> {
        let mask = &self.actors[unit].range_mask;
        self.patients(unit, false, |key| mask.contains(key))
            .min_by(|&j, &k| self.heal_order(HealFilter::HpRatio, j, k))
    }

    /// Injured allies in the healer's current range, lowest HP ratio first.
    pub fn injured_allies_in_range(&self, unit: usize) -> Vec<usize> {
        self.injured_allies_in_range_by(unit, HealFilter::HpRatio)
    }

    /// Injured allies in a fixed skill grid, without range extensions.
    pub fn injured_allies_in_grid(&self, healer: usize, grid: &[[i32; 2]]) -> Vec<usize> {
        let actor = &self.actors[healer];
        let (r, c) = actor.tile();
        let (_, mask) = ordered_range(grid, r, c, &actor.dir, 0);
        self.ordered_patients(healer, HealFilter::HpRatio, &mask)
    }

    /// Read live HP and position on each query. Most ordinary healers see a full
    /// roster, and skill triggers need only the first qualifying patient.
    fn patients(
        &self,
        healer: usize,
        include_element: bool,
        contains: impl Fn(u16) -> bool,
    ) -> impl Iterator<Item = usize> {
        self.deployed_units().filter_map(move |(j, a)| {
            let needs_hp = self.needs_ally_heal(healer, j);
            if !needs_hp && !include_element {
                return None;
            }
            let (r, c) = a.tile();
            ((0..ROWS).contains(&r)
                && (0..COLS).contains(&c)
                && contains((r * COLS + c) as u16)
                && (needs_hp || self.needs_element_heal(healer, j)))
            .then_some(j)
        })
    }

    /// HP-injured allies only. The ordinary HP order breaks any ties in the kit's filter.
    fn ordered_patients(&self, healer: usize, filter: HealFilter, mask: &RangeMask) -> Vec<usize> {
        let mut out: Vec<_> = self
            .patients(healer, false, |key| mask.contains(key))
            .collect();
        out.sort_by(|&j, &k| {
            self.heal_order(filter, j, k)
                .then_with(|| self.heal_order(HealFilter::HpRatio, j, k))
        });
        out
    }

    /// The injured allies of the healer's current range, in the order of `filter`.
    pub fn injured_allies_in_range_by(&self, unit: usize, filter: HealFilter) -> Vec<usize> {
        self.ordered_patients(unit, filter, &self.actors[unit].range_mask)
    }

    /// Sort a kit's own candidates in the order of `filter`; see [`HealFilter`].
    pub fn sort_patients(&self, filter: HealFilter, patients: &mut [usize]) {
        patients.sort_by(|&j, &k| self.heal_order(filter, j, k));
    }

    pub fn heal_order(&self, filter: HealFilter, j: usize, k: usize) -> Ordering {
        let (a, b) = (&self.actors[j], &self.actors[k]);
        let bucket = |x: &Actor, per_unit: f64| (x.hp_ratio() * per_unit + 1e-9).floor();
        let thousandths = || bucket(a, 1000.).total_cmp(&bucket(b, 1000.));
        let element = || {
            b.healable_element_injury()
                .total_cmp(&a.healable_element_injury())
        };
        match filter {
            HealFilter::HpRatio => thousandths(),
            HealFilter::HpRatioThenElement => a.hp_ratio().total_cmp(&b.hp_ratio()).then_with(element),
            HealFilter::ElementThenHpRatio => element().then_with(thousandths),
            HealFilter::HpRatioNewestFirst => a
                .hp_ratio()
                .clamp(0., 1.)
                .total_cmp(&b.hp_ratio().clamp(0., 1.))
                .then_with(|| self.newest_order(j, k)),
            HealFilter::HpRatioThenHated => a
                .hp_ratio()
                .total_cmp(&b.hp_ratio())
                .then_with(|| b.aggro_order().cmp(&a.aggro_order())),
            HealFilter::FlyFirst => b
                .flag(Flag::BlockFly)
                .cmp(&a.flag(Flag::BlockFly))
                .then_with(|| bucket(a, 10.).total_cmp(&bucket(b, 10.))),
        }
        .then(a.birth_order().cmp(&b.birth_order()))
    }

    /// The latest created first, units created in the same frame in the order they were created.
    pub fn newest_order(&self, j: usize, k: usize) -> Ordering {
        let (a, b) = (&self.actors[j], &self.actors[k]);
        b.deployed_at()
            .total_cmp(&a.deployed_at())
            .then(a.birth_order().cmp(&b.birth_order()))
    }

    // ---- profiles ----

    pub(super) fn base_aim(&self, i: usize) -> Aim {
        let p = &self.actors[i].op.as_ref().unwrap().profile;
        Aim {
            can_hit_fly: p.can_hit_fly || self.actors[i].substitute_hits_fly(),
            hit_sleep: p.hit_sleep,
            ground_only: p.ground_only,
            skip_bound: false,
            skip_buff: p.skip_enemy_buff,
            take_buff: p.take_enemy_buff,
            coverage: if p.range_tiles {
                TileCoverage::Occupied
            } else {
                TileCoverage::Collider
            },
        }
    }
    pub(super) fn attack_aim(&self, i: usize) -> Aim {
        let mut aim = self.base_aim(i);
        if let Some(can_hit_fly) = self.actors[i]
            .skill_definition()
            .filter(|_| self.actors[i].active)
            .and_then(|k| k.attack.can_hit_fly)
        {
            aim.can_hit_fly = can_hit_fly || self.actors[i].substitute_hits_fly();
        }
        aim
    }
    /// True when the unit's effective profile attacks with healing.
    pub(super) fn heals(&self, i: usize) -> bool {
        let a = &self.actors[i];
        let c = a.op.as_ref().unwrap();
        let sk = c.skill.as_ref().filter(|_| a.active);
        sk.and_then(|k| k.attack.damage).unwrap_or(c.profile.damage) == DamageType::Heal
    }
    /// The effective profile makes no attack at all (the attack phase returns before any bookkeeping).
    pub(super) fn no_attack(&self, i: usize) -> bool {
        let a = &self.actors[i];
        let c = a.op.as_ref().unwrap();
        let sk = c.skill.as_ref().filter(|_| a.active);
        a.mode_blocks_attack
            || c.profile.no_attack
            || (c.profile.no_attack_unless_skill && sk.is_none())
            || sk.is_some_and(|k| k.attack.no_attack)
            || (c.attack_windup.as_ref().is_some_and(|w| w.some_state_idle)
                && self.attack_state(i).is_some_and(|(_, t)| t.is_none()))
    }
    pub(super) fn attack_allowed(&self, i: usize, check: AttackCheck) -> bool {
        self.actors[i]
            .unit_content()
            .and_then(|c| c.attack_condition)
            .is_none_or(|allows| allows(self, i, check))
            && match check {
                AttackCheck::Target(j) => self.reached_targets(i).is_none_or(|reached| {
                    !self.actors[j].is_enemy()
                        || reached.contains(&j)
                        || self.inside_range(i, j, &self.unit_range(i))
                }),
                _ => true,
            }
    }

    fn reached_targets(&self, i: usize) -> Option<&[usize]> {
        let reached = self.actors[i].content.get::<ReachedTargets>()?;
        (!reached.0.is_empty()).then_some(&reached.0)
    }

    pub(super) fn targets(&self, i: usize) -> Vec<usize> {
        self.target_selection(i).0
    }

    pub(super) fn target_selection(&self, i: usize) -> (Vec<usize>, bool) {
        self.pursuit_targets(i).map_or_else(
            || self.targets_with_mode(i, false, false, false),
            |targets| (targets, false),
        )
    }
    /// Target acquisition of the effective profile. `range_only` is the content query "anything in range":
    /// flyers included, no blocked extras, no attack switch.
    pub fn targets_filtered(
        &self,
        i: usize,
        skip_bound: bool,
        range_only: bool,
        hit_all_blocked: bool,
    ) -> Vec<usize> {
        self.targets_with_mode(i, skip_bound, range_only, hit_all_blocked)
            .0
    }

    /// Each shot or healing pulse selects the best eligible patient.
    pub(super) fn heal_candidates(
        &self,
        i: usize,
        range_only: bool,
    ) -> (HealFilter, impl Iterator<Item = usize>) {
        let a = &self.actors[i];
        let c = a.op.as_ref().unwrap();
        let include_element = c.profile.element_heal_ratio != 0.;
        let sk = c.skill.as_ref().filter(|_| a.active);
        let limit = sk.and_then(|k| k.attack.heal_hp_at_most);
        // 行医 healers compare the HP ratio first, then the heaviest single-element injury.
        let filter = if include_element {
            HealFilter::HpRatioThenElement
        } else {
            HealFilter::HpRatio
        };
        let eligible = self
            .patients(i, include_element, |key| a.range_mask.contains(key))
            .filter(move |&j| {
                (range_only || self.attack_allowed(i, AttackCheck::Target(j)))
                    && limit.is_none_or(|max| self.actors[j].hp_ratio() <= max + 1e-9)
            });
        (filter, eligible)
    }

    #[inline]
    pub(super) fn empty_attack_grid(&self, a: &Actor, range_only: bool) -> bool {
        let p = &a.op.as_ref().unwrap().profile;
        // Blocked enemies, nearby melee fallback and friendly targets can all
        // supply a target outside the indexed footprint of the normal attack.
        p.radius.is_none()
            && (range_only
                || (!matches!(p.trait_behavior, Some(TraitBehavior::CloseMelee))
                    && a.held.is_empty()
                    && self.registered_ally_targets.is_empty()))
            && !self.buckets.occupied.overlaps(&a.range_mask)
    }

    fn targets_with_mode(
        &self,
        i: usize,
        skip_bound: bool,
        range_only: bool,
        hit_all_blocked: bool,
    ) -> (Vec<usize>, bool) {
        let a = &self.actors[i];
        let c = a.op.as_ref().unwrap();
        let p = &c.profile;
        let sk = c.skill.as_ref().filter(|_| a.active);
        if !range_only && self.no_attack(i) {
            return (vec![], false);
        }
        if self.heals(i) {
            let n = sk
                .and_then(|k| k.attack.heal_count)
                .unwrap_or(p.heal_count)
                .max(1)
                .max(sk.and_then(|k| k.max_targets).unwrap_or(p.max_targets))
                .saturating_add(a.add(Attr::MaxTargets).floor().max(0.) as usize);
            let (filter, eligible) = self.heal_candidates(i, range_only);
            if n == 1 {
                let best = eligible.min_by(|&j, &k| self.heal_order(filter, j, k));
                return (best.into_iter().collect(), false);
            }
            let mut cands: Vec<_> = eligible.collect();
            self.sort_patients(filter, &mut cands);
            cands.truncate(n);
            return (cands, false);
        }
        let close_melee =
            !range_only && matches!(p.trait_behavior, Some(TraitBehavior::CloseMelee));
        let combat = !range_only && a.cd_of_combat && self.combat_attack(i).is_some_and(|t| t.close);
        if self.empty_attack_grid(a, range_only) {
            return (Vec::new(), false);
        }
        let aim = Aim {
            can_hit_fly: range_only || self.attack_aim(i).can_hit_fly,
            hit_sleep: !range_only && p.hit_sleep,
            ground_only: p.ground_only && !range_only,
            skip_bound,
            skip_buff: if range_only { None } else { p.skip_enemy_buff },
            take_buff: p.take_enemy_buff,
            coverage: self.base_aim(i).coverage,
        };
        // A unit with a separate attack against blocked enemies uses it first: it takes the first valid
        // blocked enemy in contact order, even if its normal attack is ranged.
        if !range_only
            && !a.held.is_empty()
            && attack_selectors::direct_combat(&c.character_id, a.attack_mode)
            && let Some(target) = self.combat_target(i)
            && self.attack_allowed(i, AttackCheck::Target(target))
        {
            return (vec![target], close_melee || combat);
        }
        if close_melee
            && let Some(target) = self.blocked_targets(i, aim).find(|&j| self.attack_allowed(i, AttackCheck::Target(j)))
        {
            return (vec![target], true);
        }
        let range = p.radius.map_or_else(
            || self.enemies_in_keys(&a.range_keys, aim),
            |radius| self.collider_targets(a.position(), radius, aim),
        );
        let (mut cands, prefix) = if range_only {
            (range, 0)
        } else {
            self.attack_pool(i, aim, range)
        };
        let mut extra = if range_only {
            Vec::new()
        } else {
            self.ally_targets_in_keys(i, &a.range_keys)
        };
        let priority = sk.and_then(|k| k.target_priority).or(p.priority);
        let all = p.all_in_range || sk.is_some_and(|k| k.attack.all_in_range);
        if priority == Some(TargetPriority::Forward) {
            let (fx, fy) = displacement::forward(&a.dir);
            let mut n = 0;
            cands.retain(|&j| {
                let e = &self.actors[j];
                n += 1;
                n <= prefix || (e.x - a.x) * fx + (e.y - a.y) * fy >= 0.
            });
        }
        if !all {
            self.sort_enemy_targets(i, &mut cands[prefix..], priority);
        }
        if !range_only && (c.attack_condition.is_some() || self.reached_targets(i).is_some()) {
            cands.retain(|&j| self.attack_allowed(i, AttackCheck::Target(j)));
            extra.retain(|&j| self.attack_allowed(i, AttackCheck::Target(j)));
        }
        if close_melee && cands.is_empty() && extra.is_empty() {
            let (r, c) = a.tile();
            let keys = range_keys(&[[0, 0]], r, c, &a.dir, 0);
            let mut near = self.enemies_in_keys(&keys, aim);
            if near.is_empty() {
                near = self.ally_targets_in_keys(i, &keys);
            } else {
                self.sort_enemy_targets(
                    i,
                    &mut near,
                    sk.and_then(|k| k.target_priority).or(p.priority),
                );
            }
            near.retain(|&j| self.attack_allowed(i, AttackCheck::Target(j)));
            near.truncate(1);
            let melee = !near.is_empty();
            return (near, melee);
        }
        if all {
            cands.extend(extra);
            return (cands, combat);
        }
        if cands.is_empty() && extra.is_empty() {
            return (cands, false);
        }
        let base = if hit_all_blocked
            || sk
                .and_then(|k| k.attack.hit_all_blocked)
                .unwrap_or(p.hit_all_blocked)
        {
            a.s.block.floor().max(1.) as usize
        } else {
            sk.and_then(|k| k.max_targets)
                .unwrap_or(p.max_targets)
                .max(1)
        };
        cands.extend(extra);
        cands.truncate((base as f64 + a.add(Attr::MaxTargets)).floor().max(1.) as usize);
        (cands, combat)
    }
    pub fn sort_enemy_targets(
        &self,
        i: usize,
        cands: &mut [usize],
        priority: Option<TargetPriority>,
    ) {
        if cands.len() <= 1 {
            return;
        }
        let a = &self.actors[i];
        let sq = |e: &Actor| (e.x - a.x).powi(2) + (e.y - a.y).powi(2);
        let (fx, fy) = displacement::forward(&a.dir);
        let pv = |e: &Actor| match priority.unwrap_or_default() {
            TargetPriority::Default | TargetPriority::Fly => 0.,
            TargetPriority::Elite => f64::from(!e.elite_or_boss()),
            TargetPriority::LowDef => e.s.def,
            TargetPriority::HighDef => -e.s.def, // highest DEF first
            TargetPriority::LowHp => e.hp.get(),
            TargetPriority::Nearest => (sq(e) * 10.).floor(),
            TargetPriority::Farthest => (-sq(e) * 10.).floor(),
            TargetPriority::Blocked => f64::from(e.blocker.is_none()),
            TargetPriority::Forward => (((e.x - a.x) * fx + (e.y - a.y) * fy) * 10.).floor(),
            TargetPriority::Heaviest => -e.mass(),
            // Targets currently in an elemental burst come after the rest.
            TargetPriority::NotBurst => f64::from(e.flag(Flag::BurstLock)),
            TargetPriority::Ranged => {
                if e.enemy.as_ref().unwrap().melee {
                    1.
                } else {
                    0.
                }
            }
        };
        let hatred = matches!(
            priority.unwrap_or_default(),
            TargetPriority::Default
                | TargetPriority::Fly
                | TargetPriority::Ranged
                | TargetPriority::NotBurst
                | TargetPriority::Blocked
        );
        let placed =
            matches!(priority, Some(TargetPriority::Nearest | TargetPriority::Farthest | TargetPriority::Forward));
        let distance = |j| {
            if placed {
                return 0.;
            }
            let d = self.remaining(j);
            if hatred { (d * 10.).floor() } else { d }
        };
        // Remaining route length may walk several paths. Compute it at most once
        // per candidate, and only for ties that reach this comparison.
        let mut keyed = Vec::with_capacity(cands.len());
        for &j in cands.iter() {
            let t = &self.actors[j];
            keyed.push((
                j,
                pv(t),
                if placed { 0. } else { -t.s.taunt },
                OnceCell::new(),
            ));
        }
        keyed.sort_by(|a, b| {
            diff(a.1, b.1)
                .then(diff(a.2, b.2))
                .then_with(|| {
                    diff(
                        *a.3.get_or_init(|| distance(a.0)),
                        *b.3.get_or_init(|| distance(b.0)),
                    )
                })
                .then(a.0.cmp(&b.0))
        });
        for (dest, key) in cands.iter_mut().zip(keyed) {
            *dest = key.0;
        }
        if priority == Some(TargetPriority::Fly) {
            let mut front = 0;
            for n in 0..cands.len() {
                if self.actors[cands[n]].is_flying() {
                    cands.swap(n, front);
                    front += 1;
                }
            }
        }
    }

    // ---- skill trigger conditions ----

    fn heal_skill(&self, i: usize, k: &SkillContent) -> bool {
        k.trigger_heal
            .unwrap_or(self.actors[i].op.as_ref().unwrap().profile.damage == DamageType::Heal)
    }
    // A skill's explicit setting overrides the default, which depends on whether it uses ordinary attacks.
    fn skill_can_target_registered_ally(&self, i: usize, k: &SkillContent) -> bool {
        if k.kind == SkillKind::Passive || self.heal_skill(i, k) {
            return false;
        }
        k.ally_targets.unwrap_or_else(|| {
            !self.actors[i]
                .op
                .as_ref()
                .is_some_and(|c| c.profile.no_attack)
                && !k.attack.no_attack
                && (matches!(
                    k.kind,
                    SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                ) || k.attack.enabled)
        })
    }

    pub(super) fn default_condition(
        &self,
        i: usize,
        k: &SkillContent,
        range: Option<&[u16]>,
    ) -> bool {
        self.default_condition_with(i, k, range, true)
    }
    /// A basic range check can exclude the extra coverage provided by summons.
    pub(super) fn default_condition_with(
        &self,
        i: usize,
        k: &SkillContent,
        range: Option<&[u16]>,
        summon_areas: bool,
    ) -> bool {
        let a = &self.actors[i];
        let keys = range.unwrap_or(&a.base_keys);
        if self.heal_skill(i, k) {
            let include_element = a.op.as_ref().unwrap().profile.element_heal_ratio != 0.;
            if !summon_areas {
                // Only allies eligible for healing count toward this trigger.
                let limit = k.attack.heal_hp_at_most.unwrap_or(1.) + 1e-9;
                return self
                    .patients(i, include_element, |key| keys.contains(&key))
                    .any(|j| self.actors[j].hp_ratio() <= limit && self.official_can_heal(i, j));
            }
            return self.heal_trigger_in_keys(keys, i, k, include_element);
        }
        let aim = self.base_aim(i);
        // For a skill-only attack the trigger and the strike share the attack selector.
        if a.op
            .as_ref()
            .is_some_and(|c| c.profile.no_attack_unless_skill && c.attack_condition.is_some())
        {
            return self
                .indexed_enemies(keys, aim)
                .any(|j| self.attack_allowed(i, AttackCheck::Target(j)));
        }
        self.has_target_in_keys(keys, aim)
            || (self.skill_can_target_registered_ally(i, k)
                && !self.ally_targets_in_keys(i, keys).is_empty())
            || (matches!(
                a.op.as_ref().unwrap().profile.trait_behavior,
                Some(TraitBehavior::CloseMelee)
            ) && {
                let (r, c) = a.tile();
                let here = range_keys(&[[0, 0]], r, c, &a.dir, 0);
                self.has_target_in_keys(&here, aim)
                    || (self.skill_can_target_registered_ally(i, k)
                        && !self.ally_targets_in_keys(i, &here).is_empty())
            })
            || (!a.held.is_empty()
                && (matches!(
                        a.op.as_ref().unwrap().profile.trait_behavior,
                        Some(TraitBehavior::CloseMelee)
                    )
                    || self.blocked_first(i)
                    || attack_selectors::direct_combat(
                        a.character_id().unwrap_or_default(),
                        a.attack_mode,
                    ))
                && self.blocked_targets(i, aim).next().is_some())
            || (matches!(
                a.op.as_ref().unwrap().profile.trait_behavior,
                Some(TraitBehavior::OwnedSummonBlockRange { .. })
            ) && {
                let blocked_keys: Vec<_> = self
                    .owned_summon_blocked(i)
                    .into_iter()
                    .map(|j| {
                        let e = &self.actors[j];
                        (crate::math::floor_to_i32(e.y + 0.5), crate::math::floor_to_i32(e.x + 0.5))
                    })
                    .filter(|&(r, c)| (0..ROWS).contains(&r) && (0..COLS).contains(&c))
                    .map(|(r, c)| (r * COLS + c) as u16)
                    .collect();
                self.has_target_in_keys(&blocked_keys, aim)
                    || (self.skill_can_target_registered_ally(i, k)
                        && !self.ally_targets_in_keys(i, &blocked_keys).is_empty())
            })
            || self.extra_trigger_satisfied_with(i, k, summon_areas)
            || a.content
                .get::<ExtraSkillRange>()
                .is_some_and(|extra| self.has_target_in_keys(&extra.0, aim))
    }
    /// Replace the automatic skill trigger of this actor.
    pub fn set_skill_trigger(&mut self, i: usize, rule: SkillTrigger, grid: Option<&[[i32; 2]]>) {
        let grid = grid.filter(|grid| !grid.is_empty()).map(<[_]>::to_vec);
        self.actors[i].trigger_override = Some(Box::new((rule, grid)));
    }

    fn trigger_keys(&self, i: usize, k: &SkillContent) -> Option<Vec<u16>> {
        let a = &self.actors[i];
        let (r, c) = a.tile();
        let (rule, grid) = a.skill_trigger(k);
        let extend = if rule == SkillTrigger::ActiveRange && !k.no_range_extend {
            Self::extend_now(a).1
        } else {
            0
        };
        grid.map(|g| range_keys(g, r, c, &a.dir, extend))
    }
    pub(super) fn ally_trigger_satisfied(&self, i: usize, k: &SkillContent) -> bool {
        let keys = self.trigger_keys(i, k);
        let keys = keys.as_deref().unwrap_or(&self.actors[i].base_keys);
        self.heal_trigger_in_keys(keys, i, k, false)
    }
    fn heal_trigger_in_keys(
        &self,
        keys: &[u16],
        i: usize,
        k: &SkillContent,
        include_element: bool,
    ) -> bool {
        let limit = k.attack.heal_hp_at_most.unwrap_or(1.) + 1e-9;
        self.patients(i, include_element, |key| keys.contains(&key))
            .any(|j| self.actors[j].hp_ratio() <= limit)
    }
    /// Any listed condition can trigger the cast. Check the appropriate
    /// attack or skill tiles for an enemy or an injured healable
    /// ally. A global enemy condition covers the whole field.
    pub(super) fn official_trigger_satisfied(&self, i: usize, k: &SkillContent) -> bool {
        k.trigger_conditions
            .iter()
            .any(|&cond| self.official_condition(i, k, cond))
    }
    /// Check healing eligibility for every candidate, including the
    /// caster. Healing restrictions apply unless the healer can heal its own summon.
    pub(super) fn official_can_heal(&self, healer: usize, j: usize) -> bool {
        let a = &self.actors[j];
        !(a.flag(Flag::NoHeal) && !a.heals_through(healer)
            || a.flag(Flag::HealFree)
            || a.op.as_ref().is_some_and(|c| c.profile.no_heal))
    }
    /// Whether the condition depends on the attack range, which must then be refreshed first.
    pub(super) fn official_needs_attack(k: &SkillContent, cond: TriggerCondition) -> bool {
        match cond {
            TriggerCondition::AttackRangeEnemy | TriggerCondition::AttackRangeAlly => true,
            TriggerCondition::SkillRangeEnemy | TriggerCondition::SkillRangeAlly => {
                k.trigger_skill_range.is_none()
            }
            TriggerCondition::CustomRangeEnemy | TriggerCondition::CustomRangeAlly => {
                k.trigger_custom_range.is_none()
            }
            _ => false,
        }
    }
    pub(super) fn official_condition(
        &self,
        i: usize,
        k: &SkillContent,
        cond: TriggerCondition,
    ) -> bool {
        if Self::official_needs_attack(k, cond) {
            return self.default_condition_with(i, k, None, false);
        }
        let a = &self.actors[i];
        let (r, c) = a.tile();
        let grid = |g: &[[i32; 2]], ally: bool| {
            let keys = range_keys(g, r, c, &a.dir, 0);
            if ally {
                self.patients(i, false, |key| keys.contains(&key))
                    .any(|j| self.official_can_heal(i, j))
            } else {
                // Enemy-side devices count as enemies in explicit skill grids.
                keys.iter().any(|&key| {
                    self.enemy_grid.get(key).iter().any(|&j| {
                        let enemy = &self.actors[j];
                        enemy.alive && !enemy.hidden && enemy.grid_tiles().any(|tile| tile == key)
                    })
                }) || (self.skill_can_target_registered_ally(i, k)
                    && !self.ally_targets_in_keys(i, &keys).is_empty())
            }
        };
        match cond {
            TriggerCondition::Always => true,
            TriggerCondition::CombatOrAttack => {
                self.actors[i].is_blocking() || self.actors[i].in_attack_state(self.time())
            }
            TriggerCondition::SkillRangeEnemy | TriggerCondition::SkillRangeAlly => k
                .trigger_skill_range
                .as_deref()
                .is_some_and(|g| grid(g, cond == TriggerCondition::SkillRangeAlly)),
            TriggerCondition::CustomRangeEnemy | TriggerCondition::CustomRangeAlly => k
                .trigger_custom_range
                .as_deref()
                .is_some_and(|g| grid(g, cond == TriggerCondition::CustomRangeAlly)),
            // Global enemy checks include enemy-side devices such as the salt cannon.
            TriggerCondition::GlobalRangeEnemy => self.field_foes().next().is_some(),
            _ => false,
        }
    }
    /// The skill's own trigger, checked before an auto cast: it must find a minimum number of targets
    /// over its range.
    pub(super) fn cast_trigger_found(&self, i: usize, k: &SkillContent) -> Result<bool, String> {
        let Some(trigger) = k.cast_trigger else {
            return Err(format!("skill {} is not one of this season's skills", k.id));
        };
        let Some(trigger) = trigger else {
            return Ok(true);
        };
        let needed = trigger.min as usize;
        Ok(self.cast_target_count(i, k, &trigger.target, needed)? >= needed)
    }
    /// Stop searching as soon as the selector's minimum has been met.
    fn cast_target_count(
        &self,
        i: usize,
        k: &SkillContent,
        target: &simcore_model::skill_cast_trigger::CastTarget,
        needed: usize,
    ) -> Result<usize, String> {
        use simcore_model::skill_cast_trigger::{CastTarget, Motion};
        let a = &self.actors[i];
        let motion_ok = |j: usize, motion: Motion| match motion {
            Motion::Any => true,
            Motion::Ground => !self.actors[j].is_flying(),
            Motion::Air => self.actors[j].is_flying(),
        };
        let kit = |what: &str| -> Result<bool, String> {
            let found = a.unit_content().and_then(|c| c.kit_trigger)
                .ok_or_else(|| format!("skill {}: its automatic cast needs {what}, which the operator does not provide", k.id))?;
            Ok(found(self, i))
        };
        Ok(match *target {
            CastTarget::Owner => 1,
            CastTarget::OwnerWithout(keys) => {
                usize::from(!a.buffs.iter().any(|buff| keys.contains(&buff.key.as_str())))
            }
            CastTarget::Enemies {
                range,
                motion,
                blocked,
            } => {
                let aim = Aim {
                    can_hit_fly: motion != Motion::Ground,
                    ground_only: motion == Motion::Ground,
                    ..Default::default()
                };
                let keys = self.cast_trigger_keys(i, k, range);
                let matches = self
                    .indexed_enemies(&keys, aim)
                    .filter(|&j| motion_ok(j, motion));
                if blocked && !a.held.is_empty() {
                    let mut found: Vec<_> = matches.take(needed).collect();
                    for j in self.blocked_targets(i, aim) {
                        if motion_ok(j, motion) && !found.contains(&j) {
                            found.push(j);
                        }
                    }
                    found.len()
                } else {
                    matches.take(needed).count()
                }
            }
            CastTarget::Allies {
                range,
                motion,
                operators,
                hp_at_most,
                exclude_owner,
                injured,
                without,
                without_own,
            } => {
                let keys = self.cast_trigger_keys(i, k, range);
                self.deployed_units()
                    .filter(|&(j, b)| {
                        let (r, c) = b.tile();
                        !b.hidden
                            && (0..ROWS).contains(&r)
                            && (0..COLS).contains(&c)
                            && !(exclude_owner && j == i)
                            && (!operators || b.is_operator())
                            && (!injured || (b.hp_ratio() < 1. && !b.heal_free_for(i)))
                            && b.hp_ratio() <= hp_at_most + 1e-9
                            && motion_ok(j, motion)
                            && keys.contains(&((r * COLS + c) as u16))
                            && !b.buffs.iter().any(|buff| excludes_cast_target(buff, i, without, without_own))
                    })
                    .take(needed)
                    .count()
            }
            CastTarget::FreeTiles => self.free_summon_tiles(i).take(needed).count(),
            CastTarget::Kit => usize::from(kit("its tokens")?),
            CastTarget::KitAnd(then) => {
                if kit("a loaded bullet")? {
                    self.cast_target_count(i, k, then, needed)?
                } else {
                    0
                }
            }
            CastTarget::Unsupported => {
                return Err(format!(
                    "skill {}: casting it automatically is not supported",
                    k.id
                ));
            }
        })
    }
    /// The skill's own range, else the attack range. Live range extensions count only when `extendable`.
    fn cast_trigger_keys(
        &self,
        i: usize,
        k: &SkillContent,
        range: simcore_model::skill_cast_trigger::CastRange,
    ) -> Cow<'_, [u16]> {
        use simcore_model::skill_cast_trigger::CastRange;
        let a = &self.actors[i];
        match range {
            CastRange::Global => Cow::Borrowed(&ALL_TILES),
            CastRange::Ability { extendable } => match k.trigger_skill_range.as_ref().or(k.mode_range.as_ref()) {
                Some(grid) => {
                    let (r, c) = a.tile();
                    Cow::Owned(range_keys(
                        grid,
                        r,
                        c,
                        &a.dir,
                        if extendable { Self::extend_now(a).0 } else { 0 },
                    ))
                }
                None if extendable => Cow::Borrowed(&a.range_keys),
                None => Cow::Borrowed(&a.base_keys),
            },
            CastRange::HostOrToken { extendable } => {
                let mut keys = self.cast_trigger_keys(i, k, CastRange::Ability { extendable });
                for (j, t) in self.deployed_units() {
                    if j != i && !t.hidden && t.token.is_some_and(|token| token.owner == Some(i)) {
                        for &key in &t.range_keys {
                            if !keys.contains(&key) {
                                keys.to_mut().push(key);
                            }
                        }
                    }
                }
                keys
            }
        }
    }
    pub(super) fn tick_rule_satisfied(&self, i: usize, k: &SkillContent) -> Option<bool> {
        Some(match self.actors[i].skill_trigger(k).0 {
            SkillTrigger::SpFull => true,
            SkillTrigger::Search => self.default_condition(i, k, None),
            SkillTrigger::CustomRange => match self.trigger_keys(i, k) {
                None => self.default_condition(i, k, None),
                Some(keys) => {
                    self.has_target_in_keys(
                        &keys,
                        Aim {
                            can_hit_fly: true,
                            ..Default::default()
                        },
                    ) || (self.skill_can_target_registered_ally(i, k)
                        && !self.ally_targets_in_keys(i, &keys).is_empty())
                }
            },
            SkillTrigger::SkillRange => {
                if k.trigger_allies {
                    self.ally_trigger_satisfied(i, k)
                } else {
                    match self.trigger_keys(i, k) {
                        None => self.default_condition(i, k, None),
                        Some(keys) => {
                            self.any_enemy_in_keys(&keys)
                                || (self.skill_can_target_registered_ally(i, k)
                                    && !self.ally_targets_in_keys(i, &keys).is_empty())
                        }
                    }
                }
            }
            // Check for a target anywhere on the field.
            SkillTrigger::WholeField => {
                if self.heal_skill(i, k) {
                    let profile = &self.actors[i].op.as_ref().unwrap().profile;
                    self.patients(i, profile.element_heal_ratio != 0., |_| true)
                        .next()
                        .is_some()
                } else {
                    let aim = Aim {
                        can_hit_fly: true,
                        ..Default::default()
                    };
                    self.field_foes()
                        .any(|(j, a)| self.can_target_enemy(j, aim) && !a.flag(Flag::Sleep))
                        || (self.skill_can_target_registered_ally(i, k)
                            && !self.ally_targets_in_keys(i, &ALL_TILES).is_empty())
                }
            }
            SkillTrigger::ActiveRange => {
                let keys = self.trigger_keys(i, k);
                if k.attack.can_hit_fly == Some(true)
                    && keys.as_ref().is_some_and(|keys| {
                        self.has_target_in_keys(
                            keys,
                            Aim {
                                can_hit_fly: true,
                                ..Default::default()
                            },
                        )
                    })
                {
                    return Some(true);
                }
                self.default_condition(i, k, keys.as_deref())
            }
            SkillTrigger::Official => self.official_trigger_satisfied(i, k),
            SkillTrigger::Default if k.casts_on_tick() => self.cast_trigger_found(i, k).ok()?,
            SkillTrigger::Default
                if !self.heal_skill(i, k) && self.extra_trigger_satisfied(i, k) =>
            {
                true
            }
            SkillTrigger::Default | SkillTrigger::Never | SkillTrigger::TakeDamage => {
                return None;
            }
        })
    }
}

#[cfg(test)]
mod hit_area_tests {
    use super::*;

    #[test]
    fn range_mask_preserves_first_visit_and_extension_order() {
        let grid = [[1, 0], [0, 1], [1, 0], [0, -1], [-1, 0]];
        let (keys, mask) = ordered_range(&grid, 0, 1, "RIGHT", 2);
        assert_eq!(keys, [22, 2, 0, 23, 24, 3, 4]);
        for key in ALL_TILES {
            assert_eq!(mask.contains(key), keys.contains(&key));
        }
        assert!(!mask.contains_tile((-1, COLS)));
        assert!(!mask.contains_tile((0, COLS)));
    }

    #[test]
    fn body_hits_follow_live_positions_and_large_shapes_after_indexing() {
        let mut enemy = enemy_for_spawn(
            &json!({"test": null}),
            &Value::Null,
            &json!({"enemyKey": "test"}),
            false,
            |_, _, _| None,
        )
        .unwrap();
        enemy.trigger_radius = 0.25;
        let mut a = Actor::default();
        for shape in [
            None,
            Some(HitArea {
                w: 3.,
                h: 2.,
                dx: 0.,
                dy: 0.,
            }),
        ] {
            enemy.hit_area = shape;
            a.enemy = Some(Rc::new(enemy.clone()));
            a.place(10.5, 9.5);
            a.indexed = Some(a.position());
            let mut body = IndexedBody::default();
            for key in a.range_tiles(a.x, a.y) {
                body.record(key);
            }
            assert_eq!(body.len > 4, shape.is_some());
            a.indexed_body = body;
            // Moving within one root tile may still change a collider's overlap.
            for x in [10.5, 10.1, -0.75, 10.5] {
                let y = a.y;
                a.place(x, y);
                let live: Vec<_> = a.range_tiles(a.x, a.y).collect();
                for key in ALL_TILES {
                    assert_eq!(a.body_touches(|k| k == key), live.contains(&key));
                }
            }
        }
    }

    fn indexed_circle(shared: &Rc<Shared>, i: usize) -> Actor {
        let mut def = enemy_for_spawn(
            &json!({"test": null}), &Value::Null, &json!({"enemyKey": "test"}),
            false, |_, _, _| None,
        ).unwrap();
        def.trigger_radius = 0.25;
        let mut a = Actor { enemy: Some(Rc::new(def)), ..Actor::default() };
        a.fields.presence.join(shared, true);
        a.fields.presence.set_alive(true);
        a.place(10., 9.);
        a.fields.presence.register_late(i);
        a
    }

    #[test]
    fn a_registered_circle_marks_edges_and_corners_but_not_the_cell_interior() {
        let shared = Rc::new(Shared::default());
        let mut actors = [indexed_circle(&shared, 0)];
        let mut order = vec![0];
        assert!(shared.update_footprints(&mut actors, &mut order, 0));
        actors[0].place(10.24, 9.1);
        assert!(!actors[0].dirty);
        actors[0].place(10.25, 9.1);
        assert!(actors[0].dirty);
        actors[0].place(10.31, 9.1);
        assert_eq!(&*shared.pending_index.borrow(), &[0]);
        assert!(shared.update_footprints(&mut actors, &mut order, 0));
        assert_eq!(actors[0].indexed_body.len, 2);
        actors[0].place(10.32, 9.22);
        assert!(!actors[0].dirty);
        actors[0].place(10.32, 9.27);
        assert!(shared.update_footprints(&mut actors, &mut order, 0));
        assert_eq!(actors[0].indexed_body.len, 3);
        actors[0].place(10.33, 9.28);
        assert!(actors[0].dirty);
    }

    #[test]
    fn hiding_withdraws_the_collider_and_death_retires_only_late_slots() {
        let shared = Rc::new(Shared::default());
        let mut actors = [Actor::default(), indexed_circle(&shared, 1), Actor::default()];
        let mut order = vec![0, 1, 2];
        let ally = &mut actors[2].fields.presence;
        ally.join(&shared, false);
        ally.register_late(2);
        ally.set_alive(true);
        assert!(shared.update_footprints(&mut actors, &mut order, 1));
        actors[1].fields.presence.set_hidden(true);
        assert!(shared.update_footprints(&mut actors, &mut order, 1));
        assert_eq!(actors[1].indexed_body.len, 0);
        actors[1].fields.presence.set_hidden(false);
        assert!(shared.update_footprints(&mut actors, &mut order, 1));
        assert_eq!(actors[1].indexed_body.len, 1);
        actors[1].enemy_list_exit = Some(7);
        actors[1].fields.presence.set_alive(false);
        assert!(shared.update_footprints(&mut actors, &mut order, 1));
        assert_eq!(order, [0, 2]);
        assert_eq!(actors[1].enemy_list_exit, None);
        assert_eq!(actors[1].indexed, None);
        actors[2].fields.presence.set_alive(false);
        assert!(!shared.update_footprints(&mut actors, &mut order, 1));
        assert_eq!(order, [0]);
    }

    #[test]
    fn direct_grid_membership_matches_clipped_rotated_keys() {
        let grid = [[-1, 2], [0, 0], [2, 1], [1, -1], [-1, 2], [0, 4]];
        for dir in ["RIGHT", "UP", "LEFT", "DOWN", ""] {
            for (r, c) in [(0, 0), (9, 10), (ROWS - 1, COLS - 1), (-1, 2)] {
                let keys = range_keys(&grid, r, c, dir, 0);
                for y in -1..=ROWS {
                    for x in -1..=COLS {
                        let expected = keys
                            .iter()
                            .any(|&k| (i32::from(k) / COLS, i32::from(k) % COLS) == (y, x));
                        assert_eq!(grid_contains(&grid, (r, c), dir, (y, x)), expected);
                    }
                }
            }
        }
        assert!(!grid_contains(&[], (0, 0), "RIGHT", (0, 0)));
    }

    #[test]
    fn release_suppresses_stealth_sources_in_buff_order() {
        let mut actor = Actor::default();
        actor.fields.presence.set_alive(true);
        for (key, delay) in [("terrain", 0.), ("kit", 1.), ("item", 3.)] {
            let mut buff = Buff::new(key, Value::Null);
            buff.flags = json!({"stealth":true});
            buff.stealth_restore = delay;
            actor.put(buff);
        }
        actor.suppress_stealth_on_release();
        assert!(actor.stealthed()); // The terrain restores immediately.
        assert_eq!(actor.buffs[3].key, "stealthOff:kit");
        assert_eq!(actor.buffs[3].left, 1.);
        assert_eq!(actor.buffs[4].key, "stealthOff:item");
        assert_eq!(actor.buffs[4].left, 3.);
        actor.remove("terrain");
        assert!(!actor.stealthed());
        actor.remove("stealthOff:kit");
        assert!(actor.stealthed());
    }

    #[test]
    fn block_neighbourhood_covers_each_root_across_word_boundaries() {
        let mut grid = TileIndex::new();
        for r in 1..ROWS - 1 {
            for c in 1..COLS - 1 {
                for key in ALL_TILES {
                    grid.clear();
                    grid.insert(key, 0);
                    let (y, x) = (i32::from(key) / COLS, i32::from(key) % COLS);
                    let adjacent = (y - r).abs() <= 1 && (x - c).abs() <= 1;
                    assert_eq!(grid.around((r, c)).unwrap().next(), adjacent.then_some(0));
                }
            }
        }
        grid.clear();
        assert!(grid.around((0, 1)).is_none());
    }

    #[test]
    fn spatial_buckets_expire_together_and_keep_insertion_order() {
        let mut grid = TileIndex::new();
        for key in [7, 9, 7, 7] {
            grid.insert(key, key as usize + grid.get(key).len());
        }
        assert_eq!(grid.get(7), &[7, 8, 9]);
        assert_eq!(grid.get(9), &[9]);
        grid.clear();
        assert!(grid.get(7).is_empty() && grid.get(9).is_empty());
        grid.insert(7, 178);
        assert_eq!(grid.get(7), &[178]);
        let mut range = RangeMask::default();
        range.insert(9);
        assert!(!grid.occupied.overlaps(&range));
        let edge = *ALL_TILES.last().unwrap();
        range.insert(edge);
        grid.insert(edge, 182);
        assert!(grid.occupied.overlaps(&range));
        grid.clear();
        assert!(!grid.occupied.overlaps(&range));
        assert!(grid.get(9).is_empty());
    }

    #[test]
    fn collider_keys_fit_four_cells_near_a_corner() {
        assert_eq!(collider_keys(10.5, 9.5, 0.499).count(), 4);
    }

    #[test]
    #[should_panic(expected = "collider radius")]
    fn collider_keys_reject_unsupported_radius_before_indexing() {
        let _ = collider_keys(10., 9., 0.5).count();
    }

    #[test]
    fn offset_rectangle_and_tangent_edges() {
        let area = HitArea {
            w: 4.95,
            h: 2.95,
            dx: 1.,
            dy: 1.,
        };
        let expected: Vec<_> = (9..=11)
            .flat_map(|r| (9..=13).map(move |c| (r * COLS + c) as u16))
            .collect();
        assert_eq!(area.keys(10., 9., ROWS, COLS).collect::<Vec<_>>(), expected);
        let single = HitArea {
            w: 1.,
            h: 1.,
            dx: 0.,
            dy: 0.,
        };
        assert_eq!(single.keys(0., 0., ROWS, COLS).collect::<Vec<_>>(), [0]);
        assert_eq!(collider_keys(10.5, 9., colliders::ENEMY).count(), 2);
        assert_eq!(single.keys(-2., 0., ROWS, COLS).count(), 0);
    }
}
