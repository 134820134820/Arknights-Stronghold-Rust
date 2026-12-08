use super::*;
use crate::grid::rotate_offset;
use std::{borrow::Cow, cmp::Ordering};

pub(super) const ROWS: i32 = 19;
pub(super) const COLS: i32 = 21;
const COLLIDER: f64 = 0.1;
const ALL_TILES: [u16; (ROWS * COLS) as usize] = {
    let mut tiles = [0; (ROWS * COLS) as usize];
    let mut i = 0;
    while i < tiles.len() {
        tiles[i] = i as u16;
        i += 1;
    }
    tiles
};

/// Comparator with the reference semantics of `a - b || next`: a zero or NaN difference falls through.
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
    summon_rule: bool,
}

#[derive(Debug)]
struct DynamicSkillGrid(fn(&Battle, usize) -> Range);

#[derive(Debug)]
struct SkillTriggerOverride(SkillTrigger, Option<Range>);

impl Actor {
    pub fn front_tile(&self) -> Tile {
        let (row, col) = self.tile();
        let (dr, dc) = rotate_offset((0, 1), &self.dir);
        (row + dr, col + dc)
    }

    pub(super) fn skill_trigger<'a>(
        &'a self,
        skill: &'a SkillContent,
    ) -> (SkillTrigger, Option<&'a Range>) {
        self.content
            .get::<SkillTriggerOverride>()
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
    pub coverage: TileCoverage,
}

/// Choose attack collider overlap or occupied tiles (including a large enemy's body).
#[derive(Clone, Copy)]
pub enum RadiusOrder {
    /// Direct target selection, ordered by distance to the body.
    Body,
    /// Area targets, including sleeping enemies, ordered by center distance.
    Center,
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
    let mut keys = vec![];
    let mut add = |dr: i32, dc: i32| {
        let (ar, ac) = rotate_offset((dr, dc), dir);
        let (rr, cc) = (r + ar, c + ac);
        if rr < 0 || rr >= ROWS || cc < 0 || cc >= COLS {
            return;
        }
        let k = (rr * COLS + cc) as u16;
        if !keys.contains(&k) {
            keys.push(k);
        }
    };
    for &[dr, dc] in grid {
        add(dr, dc);
    }
    if extend > 0 {
        let mut rows: Vec<(i32, i32)> = vec![];
        for &[dr, dc] in grid {
            if let Some(slot) = rows.iter_mut().find(|v| v.0 == dr) {
                slot.1 = slot.1.max(dc);
            } else {
                rows.push((dr, dc));
            }
        }
        for (dr, mx) in rows {
            for k in 1..=extend.min(COLS) {
                add(dr, mx + k);
            }
        }
    }
    keys
}

/// Tiles touched by an enemy collider at (x, y): the tile rectangle test of the reference index.
fn collider_keys(x: f64, y: f64) -> impl Iterator<Item = u16> {
    let rho2 = COLLIDER * COLLIDER;
    let r0 = crate::math::floor_to_i32(y - COLLIDER + 0.5 + 1e-9).max(0);
    let r1 = crate::math::ceil_to_i32(y + COLLIDER - 0.5 - 1e-9).min(ROWS - 1);
    let c0 = crate::math::floor_to_i32(x - COLLIDER + 0.5 + 1e-9).max(0);
    let c1 = crate::math::ceil_to_i32(x + COLLIDER - 0.5 - 1e-9).min(COLS - 1);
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
        self.input["tag"] == "boss"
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

    /// Allied summons that use the enemy-class movement/targeting tier (e.g. Leithanien/Yan summons).
    pub fn enemy_class_ally(&self) -> bool {
        self.enemy.is_none()
            && self
                .unit_content()
                .is_some_and(|u| u.id.starts_with("enemy_"))
    }

    /// Enemy target priority: taunt first, then aggro order (larger first).
    /// Operators and tokens always rank ahead of enemy-class allied summons at equal taunt,
    /// while enemy-class allies rank by negated remaining pursuit distance.
    pub fn enemy_target_priority(&self) -> (f64, (bool, i64)) {
        let order = if self.enemy_class_ally() {
            // Fixed-point conversion with 32 fractional bits.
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

    pub fn is_ally_aura_target(&self) -> bool {
        if self.is_enemy() || !self.alive || self.hidden || self.device {
            return false;
        }
        !self.flag(Flag::Stealth) && !self.flag(Flag::Untargetable) && !self.flag(Flag::Sleep)
    }

    pub(super) fn is_exposed_enemy(&self) -> bool {
        self.enemy.is_some() && self.alive && !self.hidden && !self.flag(Flag::Untargetable)
    }

    pub fn is_area_target(&self) -> bool {
        self.is_exposed_enemy() && !self.stealth_active()
    }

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

    pub fn body_near(&self, x: f64, y: f64, radius: f64) -> bool {
        if self.hit_area().is_some() {
            self.body_distance(x, y) <= radius + 1e-9
        } else {
            let (dx, dy) = (self.x - x, self.y - y);
            dx * dx + dy * dy <= radius * radius + 1e-9
        }
    }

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
            reach(y.round_ties_even() as i32, x.round_ties_even() as i32)
        }
    }

    fn range_tiles(&self, x: f64, y: f64) -> impl Iterator<Item = u16> {
        let area = self.hit_area();
        area.into_iter()
            .flat_map(move |a| a.keys(x, y, ROWS, COLS))
            .chain(
                area.is_none()
                    .then(|| collider_keys(x, y))
                    .into_iter()
                    .flatten(),
            )
    }
}

#[derive(Debug)]
struct BaseAttackRange(Option<Cow<'static, [[i32; 2]]>>);

#[derive(Debug, Default)]
struct ExtraRange(Vec<Tile>);

#[derive(Debug, Default)]
struct AllyTargets(Vec<usize>);

impl Battle {
    pub fn face_direction(&mut self, i: usize, dir: &str) {
        let a = &mut self.actors[i];
        if a.dir != dir {
            a.fields.dir = dir.to_owned();
            if a.alive {
                self.refresh_range(i);
            }
        }
    }

    pub fn set_radius_range(&mut self, unit: usize, radius: f64) {
        let a = &mut self.actors[unit];
        a.range_keys.clear();
        for r in
            ((a.y - radius).floor() as i32).max(0)..=((a.y + radius).ceil() as i32).min(ROWS - 1)
        {
            for c in ((a.x - radius).floor() as i32).max(0)
                ..=((a.x + radius).ceil() as i32).min(COLS - 1)
            {
                if hypot(f64::from(c) - a.x, f64::from(r) - a.y) <= radius + 1e-9 {
                    a.range_keys.push((r * COLS + c) as u16);
                }
            }
        }
        a.base_keys.clone_from(&a.range_keys);
    }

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

    pub fn set_dynamic_skill_grid(&mut self, unit: usize, grid: fn(&Battle, usize) -> Range) {
        self.actors[unit]
            .fields
            .content
            .insert(DynamicSkillGrid(grid));
    }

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
            if !self.enemies_in_keys(&keys, aim).is_empty()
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
                if !self.enemies_in_keys(&keys, aim).is_empty()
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
                        !self.enemies_in_keys(range, aim).is_empty()
                            || (self.skill_can_target_registered_ally(i, skill)
                                && !self.ally_targets_in_keys(i, range).is_empty())
                    })
            })
    }

    pub fn set_base_attack_range(&mut self, unit: usize, grid: Option<&'static [[i32; 2]]>) {
        self.replace_base_attack_grid(unit, grid.map(Cow::Borrowed));
    }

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

    pub fn owned_summon_blocked_tiles(&self, owner: usize) -> Vec<Tile> {
        let actor = &self.actors[owner];
        if !actor.alive || actor.hidden {
            return Vec::new();
        }
        let mut tiles: Vec<_> = self
            .actors
            .iter()
            .filter_map(|enemy| {
                if !enemy.is_enemy() || !enemy.alive {
                    return None;
                }
                let summon = &self.actors[enemy.blocker?];
                (summon.alive && !summon.hidden && summon.summon_owner() == Some(owner)).then(
                    || {
                        (
                            (enemy.y + 0.5).floor() as i32,
                            (enemy.x + 0.5).floor() as i32,
                        )
                    },
                )
            })
            .collect();
        tiles.sort_unstable();
        tiles.dedup();
        tiles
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

    pub fn base_attack_offsets(&self, i: usize) -> Vec<Tile> {
        let actor = &self.actors[i];
        let (extend, _) = Self::extend_now(actor);
        Self::extended_grid(self.unextended_attack_grid(i), extend.min(COLS))
            .iter()
            .map(|&[r, c]| rotate_offset((r, c), &actor.dir))
            .collect()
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
        self.body_in_keys(j, &self.actors[i].range_keys)
    }

    pub fn allies_in_grid(&self, source: usize) -> Vec<usize> {
        let keys = &self.actors[source].range_keys;
        self.actors
            .iter()
            .enumerate()
            .filter_map(|(i, a)| {
                let (r, c) = a.tile();
                (a.alive
                    && !a.hidden
                    && !a.is_enemy()
                    && !a.is_device()
                    && keys.contains(&((r * COLS + c) as u16))
                    && (i == source || !a.is_isolated()))
                .then_some(i)
            })
            .collect()
    }

    /// Garrison attack range before the holder's first deployment has built its cached keys.
    pub fn in_current_or_base_range(&self, source: usize, target: usize) -> bool {
        if self.actors[source].range_keys.is_empty() {
            self.inside_range(source, target, &self.unit_range(source))
        } else {
            self.in_current_range(source, target)
        }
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
        let (r, c) = a.tile();
        let keys = range_keys(grid, r, c, &a.dir, 0);
        if target.enemy.is_some() {
            return target.range_tiles(x, y).any(|k| keys.contains(&k));
        }
        let (tr, tc) = ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32);
        tr >= 0 && tr < ROWS && tc >= 0 && tc < COLS && keys.contains(&((tr * COLS + tc) as u16))
    }
    pub(super) fn indexed_range(&self, i: usize, j: usize, grid: &[[i32; 2]]) -> bool {
        self.actors[j]
            .indexed
            .is_some_and(|pos| self.in_grid_at(i, grid, pos, &self.actors[j]))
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
        let mut max: Vec<(i32, i32)> = vec![];
        for &[r, c] in range {
            if let Some(slot) = max.iter_mut().find(|v| v.0 == r) {
                slot.1 = slot.1.max(c);
            } else {
                max.push((r, c));
            }
        }
        for (r, c) in max {
            for delta in 1..=extension {
                extended.push([r, c + delta]);
            }
        }
        std::borrow::Cow::Owned(extended)
    }

    // ---- range keys (cached on the unit; rebuilt at the same moments as the reference) ----

    fn extend_now(a: &Actor) -> (i32, i32) {
        let live = (a.add(Attr::RangeExtend) + 0.5).floor().max(0.) as i32;
        let perm = a.attrs.permanent_range;
        (live, (perm + 0.5).floor().max(0.) as i32)
    }
    pub(super) fn refresh_range(&mut self, i: usize) {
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
        let mut keys = range_keys(grid, r, col, &a.dir, ext);
        if let Some(extra) = a.content.get::<ExtraRange>() {
            for &(r, c) in &extra.0 {
                let key = (r * COLS + c) as u16;
                if (0..ROWS).contains(&r) && (0..COLS).contains(&c) && !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        let base_keys = range_keys(base_grid, r, col, &a.dir, base);
        let a = &mut self.actors[i];
        a.range_keys = keys;
        a.base_keys = base_keys;
        a.seen_extend = Some((live, base));
    }
    /// Extra attack and skill-trigger tiles are absolute, outside the base range.
    pub fn set_skill_range_targets(&mut self, i: usize, targets: &[usize]) {
        let mut keys = Vec::new();
        for &j in targets {
            let enemy = &self.actors[j];
            let area = enemy.hit_area();
            let (r, c) = (
                enemy.y.round_ties_even() as i32,
                enemy.x.round_ties_even() as i32,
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
        let a = &self.actors[i];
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
            (actor.y + 0.5).floor() as i32,
            (actor.x + 0.5).floor() as i32,
        );
        let grid = grid
            .or_else(|| actor.op.as_ref().map(|op| op.range.as_slice()))
            .unwrap_or(&[[0, 0]]);
        let keys = range_keys(grid, r, c, &actor.dir, extend);
        let enemy_side = enemy_side.unwrap_or(!actor.is_enemy());
        self.actors
            .iter()
            .enumerate()
            .filter(|&(_, unit)| {
                if !unit.alive || unit.hidden || unit.is_enemy() != enemy_side {
                    return false;
                }
                if enemy_side && (!tile_rule || unit.hit_area().is_some()) {
                    return unit.range_tiles(unit.x, unit.y).any(|k| keys.contains(&k));
                }
                let (r, c) = (
                    unit.y.round_ties_even() as i32,
                    unit.x.round_ties_even() as i32,
                );
                (0..ROWS).contains(&r)
                    && (0..COLS).contains(&c)
                    && keys.contains(&((r * COLS + c) as u16))
            })
            .map(|(index, _)| index)
            .collect()
    }

    // ---- enemy index: built once per tick after the enemy phase ----

    pub(super) fn build_enemy_index(&mut self) {
        for k in self.occupied.drain(..) {
            self.buckets[k as usize].clear();
        }
        for j in 0..self.actors.len() {
            let e = &self.actors[j];
            if e.enemy.is_none() || !e.alive || e.hidden {
                continue;
            }
            let mut count = 0;
            for k in e.range_tiles(e.x, e.y) {
                count += 1;
                let bucket = &mut self.buckets[k as usize];
                if bucket.is_empty() {
                    self.occupied.push(k);
                }
                bucket.push(j);
            }
            self.actors[j].multi = count > 1;
        }
    }
    /// Test current range against the target's body without attack eligibility filters.
    pub fn body_in_current_range(&self, source: usize, target: usize) -> bool {
        self.body_in_keys(target, &self.actors[source].range_keys)
    }
    /// Whether a unit's body touches any of the keys: an enemy by its collider, an ally by its tile.
    pub fn body_in_keys(&self, j: usize, keys: &[u16]) -> bool {
        let u = &self.actors[j];
        if u.enemy.is_some() {
            return u.range_tiles(u.x, u.y).any(|k| keys.contains(&k));
        }
        let (r, c) = u.tile();
        r >= 0 && r < ROWS && c >= 0 && c < COLS && keys.contains(&((r * COLS + c) as u16))
    }
    pub(super) fn can_target_enemy(&self, j: usize, aim: Aim) -> bool {
        let e = &self.actors[j];
        if !e.is_enemy() || !e.alive || e.hidden {
            return false;
        }
        // JS canTargetEnemy reads e.s.flags, resolving any pending HP rescale.
        if e.flag(Flag::Untargetable) || (e.flag(Flag::Sleep) && !aim.hit_sleep) {
            return false;
        }
        if e.stealthed() {
            return false;
        }
        if e.is_flying() && (!aim.can_hit_fly || aim.ground_only) {
            return false;
        }
        !(aim.skip_bound && e.flag(Flag::Bind))
            && !aim
                .skip_buff
                .is_some_and(|key| e.buffs.iter().any(|b| b.key == key))
    }

    pub fn can_target_with_profile(&self, operator: usize, enemy: usize) -> bool {
        self.can_target_enemy(enemy, self.base_aim(operator))
    }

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
        self.actors
            .iter()
            .enumerate()
            .filter(|&(j, actor)| {
                let padding = if actor.enemy_shape().is_some() {
                    0.
                } else {
                    0.1
                };
                actor.body_near(x, y, radius + padding) && self.can_target_enemy(j, aim)
            })
            .map(|(j, _)| j)
            .collect()
    }

    /// Foes whose bodies intersect the radius, ordered by distance and then spawn sequence.
    pub fn ordered_foes_in_radius(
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
            .actors
            .iter()
            .enumerate()
            .filter(|&(j, actor)| {
                !skip.contains(&j)
                    && actor.body_near(x, y, radius)
                    && match order {
                        RadiusOrder::Body => self.can_target_enemy(j, aim),
                        RadiusOrder::Center => actor.is_area_target(),
                    }
            })
            .map(|(j, actor)| {
                let distance = match order {
                    RadiusOrder::Body => actor.body_distance(x, y),
                    RadiusOrder::Center => hypot(actor.x - x, actor.y - y),
                };
                (j, distance, actor.seq)
            })
            .collect();
        hits.sort_by(|a, b| {
            let distance = match order {
                RadiusOrder::Body => diff(a.1, b.1),
                RadiusOrder::Center => a.1.total_cmp(&b.1),
            };
            distance.then(a.2.cmp(&b.2))
        });
        hits.into_iter().map(|(j, _, _)| j).collect()
    }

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
        self.indexed_enemies(keys, aim, aim.coverage)
    }

    fn indexed_enemies(&self, keys: &[u16], aim: Aim, coverage: TileCoverage) -> Vec<usize> {
        let mut out = vec![];
        let mut seen: Option<Vec<usize>> = None;
        for &k in keys {
            let tile = (i32::from(k) / COLS, i32::from(k) % COLS);
            for &j in &self.buckets[k as usize] {
                let actor = &self.actors[j];
                let multi = match coverage {
                    TileCoverage::Collider => actor.multi,
                    TileCoverage::Occupied => {
                        if actor
                            .indexed
                            .is_none_or(|pos| actor.body_tile_reach_at(tile, pos) != 0)
                        {
                            continue;
                        }
                        actor.hit_area().is_some()
                    }
                };
                if multi {
                    match &mut seen {
                        None => seen = Some(vec![j]),
                        Some(list) => {
                            if list.contains(&j) {
                                continue;
                            }
                            list.push(j);
                        }
                    }
                }
                if self.can_target_enemy(j, aim) {
                    out.push(j);
                }
            }
        }
        out
    }
    /// Enemies in attack range in tile and arrival order, before target sorting.
    pub fn unsorted_range_targets(&self, source: usize) -> Vec<usize> {
        self.enemies_in_keys(&self.actors[source].range_keys, self.base_aim(source))
    }

    /// Sorted attack candidates before any target limit, including enemies held outside the grid.
    pub fn attack_candidates(&self, i: usize, priority: Option<TargetPriority>) -> Vec<usize> {
        let aim = self.base_aim(i);
        let mut candidates = self.enemies_in_keys(&self.actors[i].range_keys, aim);
        for target in self.blocked_targets(i, aim) {
            if !candidates.contains(&target) {
                candidates.push(target);
            }
        }
        self.sort_enemy_targets(i, &mut candidates, priority);
        candidates
    }

    /// Targetable enemies in the current range in tile-index order.
    pub fn range_targets_in_index_order(&self, i: usize, ground_only: bool) -> Vec<usize> {
        self.enemies_in_keys(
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
        targets.retain(|&j| self.actors[j].is_exposed_enemy());
        self.sort_enemy_targets(i, &mut targets, None);
        targets
    }

    /// Unsorted enemy candidates in cached range order, followed by off-range blockers.
    pub fn attack_range_candidates(&self, i: usize) -> Vec<usize> {
        let aim = self.base_aim(i);
        let mut candidates = self.enemies_in_keys(&self.actors[i].range_keys, aim);
        for target in self.blocked_targets(i, aim) {
            if !candidates.contains(&target) {
                candidates.push(target);
            }
        }
        candidates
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
        let (r, c) = a.tile();
        let keys = match grid {
            Some(g) => range_keys(g, r, c, &a.dir, 0),
            None => a.range_keys.clone(),
        };
        self.enemies_in_keys(&keys, aim)
    }
    pub(super) fn any_enemy_in_keys(&self, keys: &[u16]) -> bool {
        keys.iter().any(|&k| {
            self.buckets[k as usize]
                .iter()
                .any(|&j| self.actors[j].alive)
        })
    }
    pub(super) fn blocked_targets(&self, i: usize, aim: Aim) -> Vec<usize> {
        self.actors[i]
            .held
            .iter()
            .copied()
            .filter(|&j| self.actors[j].blocker == Some(i) && self.can_target_enemy(j, aim))
            .collect()
    }
    pub fn needs_ally_heal(&self, healer: usize, target: usize) -> bool {
        let a = &self.actors[target];
        if a.is_enemy() || !a.alive || a.hidden || a.device {
            return false;
        }
        if target != healer {
            if (a.flag(Flag::NoHeal) && !a.heals_through(healer))
                || a.op.as_ref().is_some_and(|c| c.profile.no_heal)
            {
                return false;
            }
        }
        a.hp.get() < a.s.hp - 1e-6
    }

    pub fn set_ally_target(&mut self, unit: usize, on: bool) {
        if self.actors[unit].is_enemy() {
            return;
        }
        let registered = &mut self.content.get_or_default::<AllyTargets>().0;
        if on {
            if !registered.contains(&unit) {
                registered.push(unit);
            }
        } else {
            registered.retain(|&target| target != unit);
        }
    }

    fn ally_targets(&self, source: usize, matches: impl Fn(&Actor) -> bool) -> Vec<usize> {
        let Some(registered) = self.content.get::<AllyTargets>() else {
            return Vec::new();
        };
        if registered.0.contains(&source) {
            return Vec::new();
        }
        registered
            .0
            .iter()
            .copied()
            .filter(|&j| {
                let actor = &self.actors[j];
                actor.alive && !actor.hidden && matches(actor)
            })
            .collect()
    }

    pub(super) fn is_registered_ally_target(&self, target: usize) -> bool {
        self.content
            .get::<AllyTargets>()
            .is_some_and(|targets| targets.0.contains(&target))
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

    pub fn ally_targets_in_radius(
        &self,
        source: usize,
        (x, y): (f64, f64),
        radius: f64,
    ) -> Vec<usize> {
        let limit = radius * radius + 1e-9;
        self.ally_targets(source, |a| {
            let dx = a.x - x;
            let dy = a.y - y;
            dx * dx + dy * dy <= limit
        })
    }

    pub fn allies_in_radius(&self, source: usize, (x, y): (f64, f64), radius: f64) -> Vec<usize> {
        let limit = radius * radius + 1e-9;
        self.actors
            .iter()
            .enumerate()
            .filter_map(|(j, a)| {
                let dx = a.x - x;
                let dy = a.y - y;
                (a.alive
                    && !a.hidden
                    && !a.is_enemy()
                    && !a.device
                    && (j == source || !a.flag(Flag::Isolated))
                    && dx * dx + dy * dy <= limit)
                    .then_some(j)
            })
            .collect()
    }

    pub fn foes_in_radius(&self, (x, y): (f64, f64), radius: f64) -> Vec<usize> {
        self.actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.is_exposed_enemy() && !a.stealthed() && a.body_near(x, y, radius))
            .map(|(j, _)| j)
            .collect()
    }

    pub fn centre_foes_in_radius(&self, (x, y): (f64, f64), radius: f64) -> Vec<usize> {
        let limit = radius * radius + 1e-9;
        self.actors
            .iter()
            .enumerate()
            .filter_map(|(j, a)| {
                let dx = a.x - x;
                let dy = a.y - y;
                (a.is_exposed_enemy() && !a.stealthed() && dx * dx + dy * dy <= limit).then_some(j)
            })
            .collect()
    }

    /// Battle.lowestHpAllyInRange: the first injured ally of the unit's current range.
    pub fn lowest_hp_ally_in_range(&self, unit: usize) -> Option<usize> {
        self.injured_allies_in_range(unit).first().copied()
    }

    pub fn injured_allies_in_range(&self, unit: usize) -> Vec<usize> {
        self.injured_allies_in_keys(&self.actors[unit].range_keys, unit, false)
    }

    pub fn injured_allies_in_grid(&self, healer: usize, grid: &[[i32; 2]]) -> Vec<usize> {
        let actor = &self.actors[healer];
        let (r, c) = actor.tile();
        self.injured_allies_in_keys(&range_keys(grid, r, c, &actor.dir, 0), healer, false)
    }

    /// Injured allies standing on the keys, least healthy first, then by deployment order.
    pub(super) fn injured_allies_in_keys(
        &self,
        keys: &[u16],
        healer: usize,
        include_element: bool,
    ) -> Vec<usize> {
        let mut out = vec![];
        for (j, a) in self.allies() {
            if !a.alive || a.hidden || a.device {
                continue;
            }
            let (r, c) = a.tile();
            if (0..ROWS).contains(&r)
                && (0..COLS).contains(&c)
                && keys.contains(&((r * COLS + c) as u16))
                && (self.needs_ally_heal(healer, j)
                    || include_element && self.needs_element_heal(healer, j))
            {
                out.push(j);
            }
        }
        out.sort_by(|&j, &k| {
            let (a, b) = (&self.actors[j], &self.actors[k]);
            a.hp_ratio()
                .total_cmp(&b.hp_ratio())
                .then(a.seq.cmp(&b.seq))
        });
        out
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
        c.profile.no_attack
            || (c.profile.no_attack_unless_skill && sk.is_none())
            || sk.is_some_and(|k| k.attack.no_attack)
    }
    pub(super) fn attack_allowed(&self, i: usize, check: AttackCheck) -> bool {
        self.actors[i]
            .unit_content()
            .and_then(|c| c.attack_condition)
            .is_none_or(|allows| allows(self, i, check))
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
            let mut cands =
                self.injured_allies_in_keys(&a.range_keys, i, p.element_heal_ratio != 0.);
            if !range_only && c.attack_condition.is_some() {
                cands.retain(|&j| self.attack_allowed(i, AttackCheck::Target(j)));
            }
            if let Some(limit) = sk.and_then(|k| k.attack.heal_hp_at_most) {
                cands.retain(|&j| self.actors[j].hp_ratio() <= limit + 1e-9);
            }
            let mut n = sk
                .and_then(|k| k.attack.heal_count)
                .unwrap_or(p.heal_count)
                .max(1);
            let m = sk.and_then(|k| k.max_targets).unwrap_or(p.max_targets);
            if m > n {
                n = m;
            }
            cands.truncate(n.saturating_add(a.add(Attr::MaxTargets).floor().max(0.) as usize));
            return (cands, false);
        }
        let aim = Aim {
            can_hit_fly: range_only || self.attack_aim(i).can_hit_fly,
            hit_sleep: !range_only && p.hit_sleep,
            ground_only: p.ground_only && !range_only,
            skip_bound,
            skip_buff: if range_only { None } else { p.skip_enemy_buff },
            coverage: self.base_aim(i).coverage,
        };
        let close_melee =
            !range_only && matches!(p.trait_behavior, Some(TraitBehavior::CloseMelee));
        if close_melee && !a.held.is_empty() {
            let targets = a.held.iter().copied().find(|&j| {
                self.can_target_enemy(j, aim) && self.attack_allowed(i, AttackCheck::Target(j))
            });
            return (targets.into_iter().collect(), true);
        }
        let mut cands = p.radius.map_or_else(
            || self.enemies_in_keys(&a.range_keys, aim),
            |radius| self.collider_targets(a.position(), radius, aim),
        );
        if !range_only && !a.held.is_empty() {
            for j in self.blocked_targets(i, aim) {
                if !cands.contains(&j) {
                    cands.push(j);
                }
            }
        }
        let mut extra = if range_only {
            Vec::new()
        } else {
            self.ally_targets_in_keys(i, &a.range_keys)
        };
        if !range_only && c.attack_condition.is_some() {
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
        if p.all_in_range || sk.is_some_and(|k| k.attack.all_in_range) {
            cands.extend(extra);
            return (cands, false);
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
        let priority = sk.and_then(|k| k.target_priority).or(p.priority);
        self.sort_enemy_targets(i, &mut cands, priority);
        cands.extend(extra);
        cands.truncate((base as f64 + a.add(Attr::MaxTargets)).floor().max(1.) as usize);
        (cands, false)
    }
    pub fn sort_enemy_targets(
        &self,
        i: usize,
        cands: &mut Vec<usize>,
        priority: Option<TargetPriority>,
    ) {
        if cands.len() <= 1 {
            return;
        }
        let a = &self.actors[i];
        let pv = |e: &Actor| match priority.unwrap_or_default() {
            TargetPriority::Default => 0.,
            TargetPriority::Fly => {
                if e.is_flying() {
                    0.
                } else {
                    1.
                }
            }
            TargetPriority::Elite => f64::from(!e.elite_or_boss()),
            TargetPriority::LowDef => e.s.def,
            TargetPriority::HighDef => -e.s.def,
            TargetPriority::LowHp => e.hp.get(),
            TargetPriority::Nearest => e.body_distance(a.x, a.y),
            TargetPriority::Farthest => -e.body_distance(a.x, a.y),
            TargetPriority::Heaviest => -e.mass(),
            TargetPriority::NotBurst => f64::from(e.flag(Flag::BurstLock)),
            TargetPriority::Ranged => {
                if e.enemy.as_ref().unwrap().melee {
                    1.
                } else {
                    0.
                }
            }
        };
        let air = priority == Some(TargetPriority::Fly);
        let mut keyed = vec![];
        for &j in cands.iter() {
            let t = &self.actors[j];
            keyed.push((
                j,
                if t.blocker == Some(i) { 0. } else { 1. },
                pv(t),
                -t.s.taunt,
                self.remaining(j),
            ));
        }
        keyed.sort_by(|a, b| {
            (if air { diff(a.2, b.2) } else { Ordering::Equal })
                .then(diff(a.1, b.1))
                .then(diff(a.2, b.2))
                .then(diff(a.3, b.3))
                .then(diff(a.4, b.4))
                .then(a.0.cmp(&b.0))
        });
        *cands = keyed.iter().map(|k| k.0).collect();
    }

    // ---- skill trigger conditions ----

    fn heal_skill(&self, i: usize, k: &SkillContent) -> bool {
        k.trigger_heal
            .unwrap_or(self.actors[i].op.as_ref().unwrap().profile.damage == DamageType::Heal)
    }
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
                let limit = k.attack.heal_hp_at_most.unwrap_or(1.) + 1e-9;
                return self
                    .injured_allies_in_keys(keys, i, include_element)
                    .iter()
                    .any(|&j| self.actors[j].hp_ratio() <= limit && self.official_can_heal(j));
            }
            return self.heal_trigger_in_keys(keys, i, k, include_element);
        }
        let aim = self.base_aim(i);
        !self.enemies_in_keys(keys, aim).is_empty()
            || (self.skill_can_target_registered_ally(i, k)
                && !self.ally_targets_in_keys(i, keys).is_empty())
            || (matches!(
                a.op.as_ref().unwrap().profile.trait_behavior,
                Some(TraitBehavior::CloseMelee)
            ) && {
                let (r, c) = a.tile();
                let here = range_keys(&[[0, 0]], r, c, &a.dir, 0);
                !self.enemies_in_keys(&here, aim).is_empty()
                    || (self.skill_can_target_registered_ally(i, k)
                        && !self.ally_targets_in_keys(i, &here).is_empty())
            })
            || (!a.held.is_empty() && !self.blocked_targets(i, aim).is_empty())
            || (matches!(
                a.op.as_ref().unwrap().profile.trait_behavior,
                Some(TraitBehavior::OwnedSummonBlockRange { .. })
            ) && {
                let blocked_keys: Vec<_> = self
                    .owned_summon_blocked_tiles(i)
                    .into_iter()
                    .filter(|&(r, c)| (0..ROWS).contains(&r) && (0..COLS).contains(&c))
                    .map(|(r, c)| (r * COLS + c) as u16)
                    .collect();
                !self.enemies_in_keys(&blocked_keys, aim).is_empty()
                    || (self.skill_can_target_registered_ally(i, k)
                        && !self.ally_targets_in_keys(i, &blocked_keys).is_empty())
            })
            || self.extra_trigger_satisfied_with(i, k, summon_areas)
            || a.content
                .get::<ExtraSkillRange>()
                .is_some_and(|extra| !self.enemies_in_keys(&extra.0, aim).is_empty())
    }
    pub fn set_skill_trigger(&mut self, i: usize, rule: SkillTrigger, grid: Option<&[[i32; 2]]>) {
        let grid = grid.filter(|grid| !grid.is_empty()).map(<[_]>::to_vec);
        self.actors[i]
            .fields
            .content
            .insert(SkillTriggerOverride(rule, grid));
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
        self.injured_allies_in_keys(keys, i, include_element)
            .iter()
            .any(|&j| self.actors[j].hp_ratio() <= limit)
    }
    pub(super) fn official_trigger_satisfied(&self, i: usize, k: &SkillContent) -> bool {
        k.trigger_conditions
            .iter()
            .any(|&cond| self.official_condition(i, k, cond))
    }
    pub(super) fn official_can_heal(&self, j: usize) -> bool {
        let a = &self.actors[j];
        !(a.flag(Flag::NoHeal)
            || a.flag(Flag::HealFree)
            || a.op.as_ref().is_some_and(|c| c.profile.no_heal))
    }
    pub(super) fn official_needs_attack(k: &SkillContent, cond: TriggerCondition) -> bool {
        match cond {
            TriggerCondition::AttackRangeEnemy
            | TriggerCondition::AttackRangeAlly
            | TriggerCondition::CombatOrAttack => true,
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
            let attack = self.default_condition_with(i, k, None, false);
            let in_attack = cond == TriggerCondition::CombatOrAttack
                && self.actors[i].in_attack_state(self.time());
            return attack
                || in_attack
                || (cond == TriggerCondition::CombatOrAttack && self.actors[i].is_blocking());
        }
        let a = &self.actors[i];
        let (r, c) = a.tile();
        let grid = |g: &[[i32; 2]], ally: bool| {
            let keys = range_keys(g, r, c, &a.dir, 0);
            if ally {
                self.injured_allies_in_keys(&keys, i, false)
                    .iter()
                    .any(|&j| self.official_can_heal(j))
            } else {
                keys.iter().any(|&key| {
                    self.buckets[key as usize]
                        .iter()
                        .any(|&j| self.actors[j].alive)
                }) || (self.skill_can_target_registered_ally(i, k)
                    && !self.ally_targets_in_keys(i, &keys).is_empty())
            }
        };
        match cond {
            TriggerCondition::Always => true,
            TriggerCondition::SkillRangeEnemy | TriggerCondition::SkillRangeAlly => k
                .trigger_skill_range
                .as_deref()
                .is_some_and(|g| grid(g, cond == TriggerCondition::SkillRangeAlly)),
            TriggerCondition::CustomRangeEnemy | TriggerCondition::CustomRangeAlly => k
                .trigger_custom_range
                .as_deref()
                .is_some_and(|g| grid(g, cond == TriggerCondition::CustomRangeAlly)),
            TriggerCondition::GlobalRangeEnemy => {
                self.actors.iter().any(|e| e.is_enemy() && e.alive)
            }
            _ => false,
        }
    }
    pub(super) fn tick_rule_satisfied(&self, i: usize, k: &SkillContent) -> Option<bool> {
        Some(match self.actors[i].skill_trigger(k).0 {
            SkillTrigger::SpFull => true,
            SkillTrigger::Search => self.default_condition(i, k, None),
            SkillTrigger::CustomRange => match self.trigger_keys(i, k) {
                None => self.default_condition(i, k, None),
                Some(keys) => {
                    !self
                        .enemies_in_keys(
                            &keys,
                            Aim {
                                can_hit_fly: true,
                                ..Default::default()
                            },
                        )
                        .is_empty()
                        || (self.skill_can_target_registered_ally(i, k)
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
            SkillTrigger::WholeField => {
                if self.heal_skill(i, k) {
                    let profile = &self.actors[i].op.as_ref().unwrap().profile;
                    !self
                        .injured_allies_in_keys(&ALL_TILES, i, profile.element_heal_ratio != 0.)
                        .is_empty()
                } else {
                    let aim = Aim {
                        can_hit_fly: true,
                        ..Default::default()
                    };
                    self.actors
                        .iter()
                        .enumerate()
                        .any(|(j, a)| self.can_target_enemy(j, aim) && !a.flag(Flag::Sleep))
                        || (self.skill_can_target_registered_ally(i, k)
                            && !self.ally_targets_in_keys(i, &ALL_TILES).is_empty())
                }
            }
            SkillTrigger::ActiveRange => {
                let keys = self.trigger_keys(i, k);
                if k.attack.can_hit_fly == Some(true)
                    && keys.as_ref().is_some_and(|keys| {
                        !self
                            .enemies_in_keys(
                                keys,
                                Aim {
                                    can_hit_fly: true,
                                    ..Default::default()
                                },
                            )
                            .is_empty()
                    })
                {
                    return Some(true);
                }
                self.default_condition(i, k, keys.as_deref())
            }
            SkillTrigger::Official => self.official_trigger_satisfied(i, k),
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
    fn release_suppresses_stealth_sources_in_buff_order() {
        let mut actor = Actor::default();
        actor.fields.alive = true;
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
        assert_eq!(collider_keys(10.5, 9.).count(), 2);
        assert_eq!(single.keys(-2., 0., ROWS, COLS).count(), 0);
    }
}
