use serde_json::Value;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
};
pub type Tile = (i32, i32);

pub fn prep_slot(key: Option<&str>) -> bool {
    matches!(key, Some("tile_achand" | "tile_acbag"))
}

pub fn rotate_offset((row, col): Tile, facing: &str) -> Tile {
    match facing {
        "UP" => (col, -row),
        "LEFT" => (-row, -col),
        "DOWN" => (-col, row),
        _ => (row, col),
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Debug)]
pub struct Grid {
    pub rect: [i32; 4],
    prep_slots: [bool; N],
    cells: Vec<u8>,
    enemy_starts: Vec<Tile>,
    special_cells: [bool; N],
    pub obstacle: [u8; N],
    pub version: u32,
    routes: RefCell<HashMap<(Tile, Tile), Vec<Tile>>>,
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
                return Err(
                    "legacy field with prep slots requires resolving the original season pack"
                        .into(),
                );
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
    pub fn terrain_low(&self, p: Tile) -> bool {
        self.inside(p) && self.cells[key(p)] & 2 != 0
    }
    pub fn terrain_high(&self, (r, c): Tile) -> bool {
        (0..(N / W) as i32).contains(&r)
            && (0..W as i32).contains(&c)
            && self.cells[key((r, c))] & 2 == 0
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
    pub fn fly_passable(&self, p: Tile) -> bool {
        self.inside(p) && self.cells[key(p)] & (1 | 128) != 0
    }
    pub fn set_platform(&mut self, p: Tile) {
        self.obstacle[key(p)] |= 1;
        self.version += 1;
        self.routes.get_mut().clear();
    }
    pub fn set_crate(&mut self, p: Tile, on: bool) {
        self.obstacle[key(p)] = if on { 2 } else { 0 };
        self.version += 1;
        self.routes.get_mut().clear();
    }
    fn walk(&self, p: Tile, ignore: bool) -> bool {
        self.inside(p) && self.cells[key(p)] & 1 != 0 && (ignore || self.obstacle[key(p)] & 1 == 0)
    }
    fn penalty(&self, k: usize) -> i32 {
        i32::from(self.cells[k] & 4 == 0)
    }
    fn parents(&self, dest: usize, pref: bool, ignore: bool) -> ([i32; N], [Option<usize>; N]) {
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
                if !self.walk(p, ignore) {
                    continue;
                }
                let to = key(p);
                let d = distances[i]
                    + if !ignore && self.obstacle[to] == 2 {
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
        ignore: bool,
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
                    self.walk(p, ignore)
                        && (ignore || self.obstacle[key(p)] != 2)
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
    pub fn ground_reachable(&self, start: Tile, end: Tile) -> bool {
        self.inside(start)
            && self.inside(end)
            && (start == end || self.parents(key(end), false, false).0[key(start)] >= 0)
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
            .then(|| self.parents(key(end), false, true).0);
        move |p| self.inside(p) && dist.as_ref().is_some_and(|d| d[key(p)] >= 0)
    }

    fn compute_path(&self, start: Tile, end: Tile, ignore_fallback: bool) -> Vec<Tile> {
        if !self.inside(start) || !self.inside(end) {
            return vec![];
        }
        if start == end {
            return vec![end];
        }
        for ignore in [false, true] {
            if ignore && !ignore_fallback {
                break;
            }
            let (d, raw) = self.parents(key(end), false, ignore);
            if d[key(start)] < 0 {
                continue;
            }
            let o = self.smooth(&d, raw, false, ignore);
            let p = self.smooth(&d, self.parents(key(end), true, ignore).1, true, ignore);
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
                        || (cb.0 == ca.0
                            && next[a] == Some(b)
                            && collinear(pos(k), pos(a), pos(b))));
                let (target, c) = if choose { (b, cb) } else { (a, ca) };
                next[k] = Some(target);
                cost[k] = c;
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
/// Bresenham line-of-sight test for path smoothing on diagonal-capable routes: walks along the
/// longer axis from lower to higher coordinate, requiring every traversed cell and both corner
/// cells at each sideways step to be clear. When moving at most one cell sideways, the full
/// bounding rectangle must be clear so paths cannot cut past blocked corners.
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
