use serde_json::Value;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    hash::{BuildHasherDefault, Hasher},
};
pub type Tile = (i32, i32);

pub fn prep_slot(key: Option<&str>) -> bool {
    matches!(key, Some("tile_achand" | "tile_acbag"))
}

/// Rotates a grid offset given for facing RIGHT into world coordinates.
pub fn rotate_offset((row, col): Tile, facing: &str) -> Tile {
    match facing {
        "UP" => (col, -row),
        "LEFT" => (-row, -col),
        "DOWN" => (-col, row),
        _ => (row, col),
    }
}

/// Visit the additional facing-right offsets, keeping first-seen row order.
pub fn forward_extension(grid: &[[i32; 2]], extend: i32, mut visit: impl FnMut(i32, i32)) {
    if extend <= 0 {
        return;
    }
    let mut front = Vec::<(i32, i32)>::new();
    for &[r, c] in grid {
        if let Some(row) = front.iter_mut().find(|row| row.0 == r) {
            row.1 = row.1.max(c);
        } else {
            front.push((r, c));
        }
    }
    for (r, c) in front {
        for delta in 1..=extend {
            visit(r, c + delta);
        }
    }
}

const W: usize = 21;
const N: usize = W * 19;
fn pos(k: usize) -> Tile {
    ((k / W) as i32, (k % W) as i32)
}
fn key((r, c): Tile) -> usize {
    r as usize * W + c as usize
}
/// Battle limits, inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FieldRect([i32; 4]);

impl FieldRect {
    pub fn parse(rect: &Value) -> Result<Self, String> {
        let bound = |k: &str| {
            rect[k]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .ok_or("invalid rect")
        };
        let rect = [bound("r0")?, bound("r1")?, bound("c0")?, bound("c1")?];
        if rect[0] < 0
            || rect[1] >= 19
            || rect[2] < 0
            || rect[3] >= 21
            || rect[0] > rect[1]
            || rect[2] > rect[3]
        {
            return Err("invalid rectangle".into());
        }
        Ok(Self(rect))
    }

    pub fn contains(self, row: i64, col: i64) -> bool {
        let [r0, r1, c0, c1] = self.0;
        (i64::from(r0)..=i64::from(r1)).contains(&row)
            && (i64::from(c0)..=i64::from(c1)).contains(&col)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Passage {
    Ground,
    Terrain,
    Flight,
}

#[derive(Debug)]
struct FlowField {
    next: [Option<usize>; N],
    distance: [i32; N],
}

/// Mixes the small integers of a tile. Every walking enemy looks its flow field up several times a frame.
#[derive(Default)]
struct TileHasher(u64);
impl Hasher for TileHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u8(b);
        }
    }
    fn write_u8(&mut self, x: u8) {
        self.write_i32(x.into());
    }
    fn write_i32(&mut self, x: i32) {
        self.0 = (self.0 ^ x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    }
}

#[derive(Debug)]
pub struct Grid {
    pub rect: [i32; 4],
    prep_slots: [bool; N],
    cells: Vec<u8>, // bitmask built from the stage data
    enemy_starts: Vec<Tile>,
    special_cells: [bool; N],
    pub obstacle: [u8; N],
    pub version: u32,
    routes: RefCell<HashMap<(Tile, Tile), Vec<Tile>>>,
    flow_fields: RefCell<HashMap<(Tile, bool), FlowField, BuildHasherDefault<TileHasher>>>,
}
impl Grid {
    pub fn new(rect: &Value, cells: &Value) -> Result<Self, String> {
        Self::for_field(FieldRect::parse(rect)?, cells)
    }

    pub fn for_field(rect: FieldRect, cells: &Value) -> Result<Self, String> {
        let cells: Vec<_> = cells
            .as_array()
            .ok_or("missing tiles")?
            .iter()
            .map(|x| {
                x.as_u64()
                    .and_then(|v| u8::try_from(v).ok())
                    .ok_or("invalid tile")
            })
            .collect::<Result<_, _>>()?;
        if cells.len() != N {
            return Err("invalid tile count".into());
        }
        Ok(Self {
            rect: rect.0,
            cells,
            prep_slots: [false; N],
            enemy_starts: Vec::new(),
            special_cells: [false; N],
            obstacle: [0; N],
            version: 0,
            routes: Default::default(),
            flow_fields: Default::default(),
        })
    }
    pub fn for_stage(rect: FieldRect, stage: &Value) -> Result<Self, String> {
        let mut grid = Self::for_field(rect, &stage["cells"])?;
        match stage.get("prepSlots") {
            Some(indices) => {
                for idx in indices.as_array().ok_or("invalid prepSlots")? {
                    let i = idx
                        .as_u64()
                        .filter(|&i| i < N as u64)
                        .ok_or("invalid prep slot")? as usize;
                    grid.prep_slots[i] = true;
                    grid.cells[i] &= !(4 | 16 | 64);
                }
            }
            None if stage["tileKeys"]
                .as_array()
                .is_some_and(|keys| keys.iter().any(|k| prep_slot(k.as_str()))) =>
            {
                return Err("a stage with bench tiles must list its prepSlots".into());
            }
            None => {}
        }
        Ok(grid)
    }

    pub fn combat_tile(&self, p: Tile) -> bool {
        self.inside(p) && !self.prep_slots[key(p)]
    }

    pub fn inside(&self, (r, c): Tile) -> bool {
        r >= self.rect[0] && r <= self.rect[1] && c >= self.rect[2] && c <= self.rect[3]
    }
    /// Enemy start tiles in row-major order, clipped to the active field.
    pub fn load_enemy_starts(&mut self, cells: &[Value]) {
        for (flag, value) in self.special_cells.iter_mut().zip(cells) {
            *flag = value.as_str().is_some_and(|kind| !kind.is_empty());
        }
        self.enemy_starts = cells
            .iter()
            .take(N)
            .enumerate()
            .filter_map(|(i, value)| {
                let tile = pos(i);
                (value == "start" && self.inside(tile)).then_some(tile)
            })
            .collect();
    }

    pub fn enemy_start_tiles(&self) -> impl Iterator<Item = Tile> + '_ {
        self.enemy_starts.iter().copied()
    }

    pub fn is_goal(&self, p: Tile) -> bool {
        self.inside(p) && self.cells[key(p)] & 32 != 0
    }
    pub fn deep_water(&self, p: Tile) -> bool {
        self.inside(p) && self.cells[key(p)] & 8 != 0
    }
    pub fn low(&self, p: Tile) -> bool {
        self.terrain_low(p) && self.obstacle[key(p)] & 1 == 0
    }
    /// Low ground by tile height, whatever temporary obstacles stand on it.
    pub fn terrain_low(&self, p: Tile) -> bool {
        self.inside(p) && self.cells[key(p)] & 2 != 0
    }
    /// Whether the tile exists in the full stage, independently of the active field.
    pub fn on_stage((r, c): Tile) -> bool {
        (0..(N / W) as i32).contains(&r) && (0..W as i32).contains(&c)
    }

    /// High ground anywhere on the stage, independent of the active field and obstacles.
    pub fn terrain_high(&self, p: Tile) -> bool {
        Self::on_stage(p) && self.cells[key(p)] & 2 == 0
    }
    /// Ground units may walk this tile (obstacles aside).
    pub fn passable(&self, p: Tile) -> bool {
        self.inside(p) && self.cells[key(p)] & 1 != 0
    }
    /// A destination for deliberate flight has ground or air passage and no stage marker.
    pub fn fly_destination(&self, p: Tile) -> bool {
        self.combat_tile(p) && self.cells[key(p)] & (1 | 128) != 0 && !self.special_cells[key(p)]
    }

    /// Raw build permission, independent of height, walkability and temporary obstacles.
    pub fn buildable(&self, p: Tile) -> bool {
        self.inside(p) && self.cells[key(p)] & (64 | 16) != 0
    }
    pub fn can_stand_ranged(&self, p: Tile) -> bool {
        self.inside(p) && self.cells[key(p)] & 16 != 0
    }
    pub fn can_stand(&self, p: Tile) -> bool {
        self.inside(p) && self.cells[key(p)] & 4 != 0 && self.obstacle[key(p)] & 1 == 0
    }
    pub fn ground_terrain(&self, p: Tile) -> bool {
        self.walk(p, true)
    }
    /// Flow-field walkability includes destructible crates but excludes hard blocks.
    pub fn walkable(&self, p: Tile) -> bool {
        self.walk(p, false)
    }
    pub fn ground_passable(&self, p: Tile) -> bool {
        self.walkable(p) && self.obstacle[key(p)] == 0
    }
    /// First matching ground tile in pursuit order, including the starting tile.
    /// Crates block this walk. Each cell enters the queue at most once.
    pub fn first_ground_path<T>(
        &self,
        start: Tile,
        goal: impl Fn(Tile) -> Option<T>,
    ) -> Option<(Vec<Tile>, T)> {
        if !self.ground_passable(start) {
            return None;
        }
        const { assert!(N < u16::MAX as usize) };
        let mut prev = [u16::MAX; N];
        let mut queue = [0_u16; N];
        let root = key(start) as u16;
        queue[0] = root;
        prev[root as usize] = root;
        let mut head = 0;
        let mut end = 1;
        while head < end {
            let current = queue[head];
            head += 1;
            let tile = pos(current as usize);
            if let Some(target) = goal(tile) {
                let mut path = vec![tile];
                let mut p = current;
                while p != root {
                    p = prev[p as usize];
                    path.push(pos(p as usize));
                }
                path.reverse();
                return Some((path, target));
            }
            for (dr, dc) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
                let next = (tile.0 + dr, tile.1 + dc);
                if self.ground_passable(next) {
                    let q = key(next);
                    if prev[q] == u16::MAX {
                        prev[q] = current;
                        queue[end] = q as u16;
                        end += 1;
                    }
                }
            }
        }
        None
    }

    pub fn fly_passable(&self, p: Tile) -> bool {
        self.inside(p) && self.cells[key(p)] & (1 | 128) != 0
    }
    pub fn set_platform(&mut self, p: Tile) {
        self.obstacle[key(p)] |= 1;
        self.version += 1;
        self.routes.get_mut().clear();
        self.flow_fields.get_mut().clear();
    }
    pub fn set_crate(&mut self, p: Tile, on: bool) {
        self.obstacle[key(p)] = if on { 2 } else { 0 };
        self.version += 1;
        self.routes.get_mut().clear();
        self.flow_fields.get_mut().clear();
    }
    fn walk(&self, p: Tile, ignore: bool) -> bool {
        self.inside(p) && self.cells[key(p)] & 1 != 0 && (ignore || self.obstacle[key(p)] & 1 == 0)
    }
    fn penalty(&self, k: usize) -> i32 {
        i32::from(self.cells[k] & 4 == 0)
    }
    fn traversable(&self, p: Tile, passage: Passage) -> bool {
        match passage {
            Passage::Ground => self.walkable(p),
            Passage::Terrain => self.ground_terrain(p),
            Passage::Flight => self.fly_passable(p),
        }
    }
    fn parents(&self, dest: usize, pref: bool, passage: Passage) -> ([i32; N], [Option<usize>; N]) {
        let mut distances = [-1; N];
        let mut parent = [None; N];
        let mut penalties = [0; N];
        let mut queued = [false; N];
        distances[dest] = 0;
        let mut q = VecDeque::from([dest]);
        while let Some(i) = q.pop_front() {
            queued[i] = false;
            let (r, c) = pos(i);
            for p in [(r + 1, c), (r, c + 1), (r - 1, c), (r, c - 1)] {
                if !self.traversable(p, passage) {
                    continue;
                }
                let to = key(p);
                let d = distances[i]
                    + if passage == Passage::Ground && self.obstacle[to] == 2 {
                        1000
                    } else {
                        1
                    };
                let v = if pref {
                    penalties[i] + self.penalty(to)
                } else {
                    0
                };
                if distances[to] < 0 || (d, v) < (distances[to], penalties[to]) {
                    distances[to] = d;
                    penalties[to] = v;
                    parent[to] = Some(i);
                    if !queued[to] {
                        q.push_back(to);
                        queued[to] = true;
                    }
                }
            }
        }
        (distances, parent)
    }
    fn smooth(
        &self,
        d: &[i32; N],
        parent: [Option<usize>; N],
        pref: bool,
        passage: Passage,
    ) -> [Option<usize>; N] {
        let mut next = parent;
        let mut chain = [N; N];
        for a in 0..N {
            let Some(mut b) = next[a] else { continue };
            if pref {
                let mut cur = Some(a);
                while let Some(k) = cur {
                    chain[k] = a;
                    cur = parent[k];
                }
            }
            while let Some(to) = next[b] {
                if !ray(pos(a), pos(to), |p| {
                    self.traversable(p, passage)
                        && (passage != Passage::Ground || self.obstacle[key(p)] != 2)
                        && (!pref
                            || self.penalty(key(p)) == 0
                            || (chain[key(p)] == a && d[key(p)] >= d[to]))
                }) {
                    break;
                }
                b = to;
            }
            next[a] = Some(b);
        }
        next
    }
    pub fn path(&self, start: Tile, end: Tile) -> Vec<Tile> {
        let path = self.field_path(start, end);
        if path.is_empty() { vec![end] } else { path }
    }
    /// Whether a ground path around the obstacles exists. The distance search alone answers that.
    pub fn ground_reachable(&self, start: Tile, end: Tile) -> bool {
        self.inside(start)
            && self.inside(end)
            && (start == end || self.parents(key(end), false, Passage::Ground).0[key(start)] >= 0)
    }

    pub fn field_path(&self, start: Tile, end: Tile) -> Vec<Tile> {
        if let Some(path) = self.routes.borrow().get(&(start, end)) {
            return path.clone();
        }
        let path = self.compute_path(start, end, true);
        self.routes.borrow_mut().insert((start, end), path.clone());
        path
    }
    /// `waypoints` without the ordinary route's obstacle-ignoring fallback.
    pub fn strict_field_path(&self, start: Tile, end: Tile) -> Vec<Tile> {
        self.compute_path(start, end, false)
    }

    /// One flow field for testing whether each passable tile can reach the goal.
    pub fn ground_goal_field(&self, end: Tile) -> impl Fn(Tile) -> bool + '_ {
        let dist = self
            .inside(end)
            .then(|| self.parents(key(end), false, Passage::Terrain).0);
        move |p| self.inside(p) && dist.as_ref().is_some_and(|d| d[key(p)] >= 0)
    }

    fn compute_path(&self, start: Tile, end: Tile, ignore_fallback: bool) -> Vec<Tile> {
        if !self.inside(start) || !self.inside(end) {
            return vec![];
        }
        if start == end {
            return vec![end];
        }
        for passage in [Passage::Ground, Passage::Terrain] {
            if passage == Passage::Terrain && !ignore_fallback {
                break;
            }
            let next = self.compute_field(end, passage).next;
            if next[key(start)].is_none() {
                continue;
            }
            let mut path = vec![];
            let mut cur = key(start);
            while let Some(k) = next[cur] {
                path.push(pos(k));
                cur = k;
            }
            return path;
        }
        vec![]
    }
    /// A valid ground-flow node leads to its safe next tile. An unreachable tile has no direction.
    pub fn ground_flow_path(&self, start: Tile, end: Tile) -> Vec<Tile> {
        if !self.walkable(start) || !self.walkable(end) {
            return Vec::new();
        }
        let mut fields = self.flow_fields.borrow_mut();
        let field = fields
            .entry((end, false))
            .or_insert_with(|| self.compute_field(end, Passage::Ground));
        let mut path = Vec::new();
        let mut current = key(start);
        while let Some(node) = field.next[current] {
            path.push(pos(node));
            current = node;
        }
        path
    }

    /// The cursor estimates distance with the original path cost and the
    /// direction to the smoothed successor, even while turning or blocked.
    pub fn flow_node(&self, start: Tile, end: Tile, flying: bool) -> Option<(i32, Option<Tile>)> {
        let passage = if flying {
            Passage::Flight
        } else {
            Passage::Ground
        };
        if !self.traversable(start, passage) || !self.traversable(end, passage) {
            return None;
        }
        let mut fields = self.flow_fields.borrow_mut();
        let field = fields
            .entry((end, flying))
            .or_insert_with(|| self.compute_field(end, passage));
        let k = key(start);
        let distance = field.distance[k];
        (distance >= 0).then(|| (distance, field.next[k].map(pos)))
    }

    fn compute_field(&self, end: Tile, passage: Passage) -> FlowField {
        let (d, raw) = self.parents(key(end), false, passage);
        let o = self.smooth(&d, raw, false, passage);
        // Flight costs one per cardinal step, independent of terrain and destructible crates.
        if passage == Passage::Flight {
            return FlowField {
                next: o,
                distance: d,
            };
        }
        let p = self.smooth(&d, self.parents(key(end), true, passage).1, true, passage);
        let mut next = [None; N];
        let mut cost = [(0, 0); N];
        let mut order: Vec<_> = (0..N).filter(|&k| o[k].is_some()).collect();
        order.sort_by_key(|&k| (d[k], k));
        for k in order {
            let a = o[k].unwrap();
            let b = p[k].unwrap();
            let path_cost = |to| {
                let (mut dry, mut wet) = cost[to];
                cross(pos(k), pos(to), |t| {
                    dry += self.penalty(key(t));
                    wet += i32::from(self.cells[key(t)] & 8 != 0);
                });
                (dry, wet)
            };
            let ca = path_cost(a);
            let cb = path_cost(b);
            let choose = b != a
                && cb.1 <= ca.1
                && (cb.0 < ca.0
                    || (cb.0 == ca.0 && next[a] == Some(b) && collinear(pos(k), pos(a), pos(b))));
            let (target, c) = if choose { (b, cb) } else { (a, ca) };
            next[k] = Some(target);
            cost[k] = c;
        }
        FlowField { next, distance: d }
    }

    /// Obstacle tiles include solid obstacles and destructible crates.
    pub fn obstacle_like(&self, p: Tile) -> bool {
        !Self::on_stage(p) || self.cells[key(p)] & 1 == 0 || self.obstacle[key(p)] != 0
    }

    pub fn straight(&self, x: f64, y: f64, p: Tile) -> bool {
        let (mut r, mut c) = (crate::math::round_to_i32(y), crate::math::round_to_i32(x));
        let (dx, dy) = (p.1 as f64 - x, p.0 as f64 - y);
        let (sc, sr) = (if dx > 0. { 1 } else { -1 }, if dy > 0. { 1 } else { -1 });
        let (mut tx, mut ty) = (
            if dx == 0. {
                f64::INFINITY
            } else {
                (c as f64 + 0.5 * sc as f64 - x) / dx
            },
            if dy == 0. {
                f64::INFINITY
            } else {
                (r as f64 + 0.5 * sr as f64 - y) / dy
            },
        );
        let clear = |t| t == p || (self.walk(t, false) && self.obstacle[key(t)] != 2);
        while (r, c) != p && (tx < 1. || ty < 1.) {
            if (tx - ty).abs() < 1e-9 {
                if !clear((r, c + sc)) || !clear((r + sr, c)) {
                    return false;
                }
                c += sc;
                r += sr;
                tx += (1. / dx).abs();
                ty += (1. / dy).abs();
            } else if tx < ty {
                c += sc;
                tx += (1. / dx).abs();
            } else {
                r += sr;
                ty += (1. / dy).abs();
            }
            if !clear((r, c)) {
                return false;
            }
        }
        true
    }
}
fn collinear(a: Tile, b: Tile, c: Tile) -> bool {
    (b.0 - a.0) * (c.1 - a.1) == (b.1 - a.1) * (c.0 - a.0)
        && (b.0 - a.0) * (c.0 - b.0) + (b.1 - a.1) * (c.1 - b.1) > 0
}
/// Line test for smoothing routes that allow diagonal moves. The line is walked along its longer axis,
/// always from the lower coordinate to the higher; every cell on it must be clear and, where it steps
/// sideways, both cells at that corner too. When the line moves at most one cell sideways, every cell of
/// the rectangle spanned by its ends must be clear first, so a knight's move past a blocked corner is not
/// a shortcut.
fn ray(a: Tile, b: Tile, clear: impl Fn(Tile) -> bool) -> bool {
    let steep = (b.1 - a.1).abs() < (b.0 - a.0).abs();
    let (mut x0, mut y0, mut x1, mut y1) = if steep {
        (a.0, a.1, b.0, b.1)
    } else {
        (a.1, a.0, b.1, b.0)
    };
    if x1 < x0 {
        std::mem::swap(&mut x0, &mut x1);
        std::mem::swap(&mut y0, &mut y1);
    }
    let cell = |x: i32, y: i32| if steep { (x, y) } else { (y, x) };
    let (dx, dy) = (x1 - x0, (y1 - y0).abs());
    let step = if y0 < y1 { 1 } else { -1 };
    if dy < 2 {
        for r in a.0.min(b.0)..=a.0.max(b.0) {
            for c in a.1.min(b.1)..=a.1.max(b.1) {
                if !clear((r, c)) {
                    return false;
                }
            }
        }
    }
    let mut err = -dx;
    let mut y = y0;
    for x in x0..=x1 {
        if !clear(cell(x, y)) {
            return false;
        }
        err += 2 * dy;
        if x < x1 && err >= 0 {
            if !clear(cell(x, y + step)) || !clear(cell(x + 1, y)) {
                return false;
            }
            y += step;
            err -= 2 * dx;
        }
    }
    true
}
fn cross((mut r, mut c): Tile, (er, ec): Tile, mut visit: impl FnMut(Tile)) {
    let (dy, dx) = ((er - r).abs(), (ec - c).abs());
    let (sr, sc) = ((er - r).signum(), (ec - c).signum());
    let (mut kx, mut ky) = (1, 1);
    while (r, c) != (er, ec) {
        let tx = if kx <= dx {
            (2 * kx - 1) * dy
        } else {
            i32::MAX
        };
        let ty = if ky <= dy {
            (2 * ky - 1) * dx
        } else {
            i32::MAX
        };
        if tx <= ty {
            c += sc;
            kx += 1;
        }
        if ty <= tx {
            r += sr;
            ky += 1;
        }
        visit((r, c));
    }
}

#[cfg(test)]
mod ray_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ground_search_can_visit_every_cell_and_checks_the_start_first() {
        let rect = json!({"r0":0,"r1":18,"c0":0,"c1":20});
        let grid = Grid::new(&rect, &json!(vec![3; N])).unwrap();
        let (path, goal) = grid
            .first_ground_path((0, 0), |p| (p == (18, 20)).then_some(p))
            .unwrap();
        assert_eq!(path.len(), 39);
        assert_eq!(path.last(), Some(&goal));
        assert_eq!(grid.first_ground_path(goal, Some), Some((vec![goal], goal)));
        assert!(grid.first_ground_path((0, 0), |_| None::<()>).is_none());
    }

    #[test]
    fn narrow_rectangle_and_corner_cells_are_checked_in_both_directions() {
        for (a, b, obstruction) in [
            ((0, 0), (1, 3), (1, 0)),
            ((0, 0), (3, 1), (0, 1)),
            ((0, 2), (3, 0), (1, 2)),
            ((0, 0), (2, 2), (0, 1)),
        ] {
            for (from, to) in [(a, b), (b, a)] {
                assert!(ray(from, to, |_| true));
                assert!(!ray(from, to, |p| p != obstruction));
            }
        }
    }

    #[test]
    fn flight_cost_crosses_air_tiles_and_crates_without_reusing_ground_costs() {
        let mut cells = vec![1; N];
        cells[key((0, 1))] = 128;
        let mut grid = Grid::new(&json!({"r0":0,"r1":1,"c0":0,"c1":3}), &json!(cells)).unwrap();
        grid.set_crate((0, 2), true);
        assert_eq!(grid.flow_node((0, 0), (0, 3), false).unwrap().0, 5);
        assert_eq!(
            grid.flow_node((0, 0), (0, 3), true),
            Some((3, Some((0, 3))))
        );
        assert_eq!(grid.flow_node((0, 0), (0, 3), false).unwrap().0, 5);
    }

    #[test]
    fn ground_flow_recomputes_after_obstacles_and_rejects_unreachable_nodes() {
        let mut grid =
            Grid::new(&json!({"r0":0,"r1":1,"c0":0,"c1":2}), &json!(vec![1; N])).unwrap();
        assert_eq!(grid.ground_flow_path((0, 0), (0, 2)), [(0, 2)]);
        grid.set_platform((0, 1));
        assert_eq!(grid.ground_flow_path((0, 0), (0, 2)).first(), Some(&(1, 0)));
        grid.set_platform((1, 1));
        assert!(grid.ground_flow_path((0, 0), (0, 2)).is_empty());
        assert!(
            !grid.field_path((0, 0), (0, 2)).is_empty(),
            "the plain field path ignores platforms"
        );
        assert!(grid.ground_flow_path((0, 1), (0, 2)).is_empty());
    }

    #[test]
    fn off_center_rejoin_checks_the_segment_it_actually_travels() {
        let mut grid =
            Grid::new(&json!({"r0":0,"r1":2,"c0":0,"c1":3}), &json!(vec![1; N])).unwrap();
        grid.set_platform((1, 0));
        // The tile-to-tile smoothing rectangle includes (1,0), but this off-center segment misses it.
        assert!(!ray((0, 0), (1, 3), |p| grid.ground_passable(p)));
        assert!(grid.straight(0.4, 0., (1, 3)));
        grid.set_crate((0, 1), true);
        assert!(!grid.straight(0.4, 0., (1, 3)));
    }
}
