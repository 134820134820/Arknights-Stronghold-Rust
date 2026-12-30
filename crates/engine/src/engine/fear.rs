use super::*;
use std::collections::BTreeSet;

// Radius and half-angle of the fan, maximum checkpoint distance in four-way steps,
// and size of the square used to jitter the checkpoint.
const RADIUS: f64 = 10.;
const HALF_COS: f64 = std::f64::consts::FRAC_1_SQRT_2;
const REACH: usize = 5;
const JITTER: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stamp {
    pub hit: (f64, f64),
    pub source: (f64, f64),
}

#[derive(Debug, Default)]
pub(super) struct Movement {
    stamp: Option<Stamp>,
    tiles: Vec<Tile>,
    path: Vec<(f64, f64)>,
    next: usize,
    tile: Tile,
    goal: (f64, f64),
    grid_version: u32,
    last: (f64, f64),
}

fn reachable_tiles(grid: &Grid, actor: &Actor, stamp: Option<Stamp>) -> Vec<Tile> {
    let Some(stamp) = stamp else {
        return Vec::new();
    };
    let (x, y) = stamp.hit;
    let (dx, dy) = (x - stamp.source.0, y - stamp.source.1);
    let len = hypot(dx, dy);
    if len <= 1e-9 {
        return Vec::new();
    }
    let (ux, uy) = (dx / len, dy / len);
    let fly = actor.enemy.as_ref().is_some_and(|d| d.flying);
    let goal = actor.route.legs.iter().rev().find_map(|leg| match leg {
        Leg::Move(checkpoint, true) if !fly => Some(checkpoint.tile),
        _ => None,
    });
    let reaches_goal = goal.map(|tile| grid.ground_goal_field(tile));
    let [r0, r1, c0, c1] = grid.rect;
    let mut out = Vec::new();
    for r in r0..=r1 {
        for c in c0..=c1 {
            let (vx, vy) = (f64::from(c) - x, f64::from(r) - y);
            let l = hypot(vx, vy);
            if l > RADIUS + 1e-9 || (l > 1e-9 && vx * ux + vy * uy < HALF_COS * l - 1e-9) {
                continue;
            }
            let tile = (r, c);
            if !grid.is_goal(tile)
                && (if fly {
                    grid.fly_passable(tile)
                } else {
                    grid.passable(tile)
                })
                && reaches_goal.as_ref().is_none_or(|reaches| reaches(tile))
            {
                out.push(tile);
            }
        }
    }
    out
}

fn open(grid: &Grid, fly: bool, tile: Tile) -> bool {
    if fly {
        grid.fly_passable(tile)
    } else {
        grid.ground_passable(tile)
    }
}

fn steps_within_reach(grid: &Grid, fly: bool, from: Tile, to: Tile) -> bool {
    if from == to {
        return true;
    }
    if !open(grid, fly, to) {
        return false;
    }
    let mut seen = BTreeSet::from([from]);
    let mut frontier = vec![from];
    for _ in 0..REACH {
        let mut next = Vec::new();
        for (r, c) in frontier {
            for tile in [(r + 1, c), (r, c + 1), (r - 1, c), (r, c - 1)] {
                if tile == to {
                    return true;
                }
                if open(grid, fly, tile) && seen.insert(tile) {
                    next.push(tile);
                }
            }
        }
        frontier = next;
    }
    false
}

fn here(grid: &Grid, a: &Actor) -> Tile {
    let [r0, r1, c0, c1] = grid.rect;
    let (r, c) = a.tile();
    (r.clamp(r0, r1), c.clamp(c0, c1))
}

impl Movement {
    fn plan(&mut self, grid: &Grid, actor: &Actor, fly: bool) -> bool {
        let start = here(grid, actor);
        let mut path = Vec::new();
        if !fly && self.tile != start {
            if !open(grid, false, self.tile) {
                return false;
            }
            let mut way = grid.strict_field_path(start, self.tile);
            if way.pop().is_none() {
                return false;
            }
            let first = way.first().copied().unwrap_or(self.tile);
            if actor.position() != (f64::from(start.1), f64::from(start.0))
                && !grid.straight(actor.x, actor.y, first)
            {
                path.push((f64::from(start.1), f64::from(start.0)));
            }
            path.extend(way.into_iter().map(|(r, c)| (f64::from(c), f64::from(r))));
        }
        path.push(self.goal);
        self.path = path;
        self.next = 0;
        self.grid_version = grid.version;
        true
    }

    fn pick(&mut self, grid: &Grid, actor: &Actor, rng: &mut Rng, fly: bool) {
        let start = here(grid, actor);
        let mut tile = start;
        if !self.tiles.is_empty() {
            let i = (rng.draw() * self.tiles.len() as f64).floor() as usize;
            let candidate = self.tiles[i];
            if steps_within_reach(grid, fly, start, candidate) {
                tile = candidate;
            } else {
                self.tiles.remove(i);
            }
        }
        let ox = (rng.draw() - 0.5) * JITTER;
        let oy = (rng.draw() - 0.5) * JITTER;
        let mut aim = |tile: Tile| {
            self.tile = tile;
            self.goal = (f64::from(tile.1) + ox, f64::from(tile.0) + oy);
            self.plan(grid, actor, fly)
        };
        if !aim(tile) {
            aim(start);
        }
    }
}

impl Battle {
    pub(super) fn move_feared(&mut self, i: usize) {
        let dt = self.dt();
        let a = &mut self.actors[i];
        let stamp = a.buffs.iter().filter(|b| b.fear.is_some()).max_by_key(|b| b.seq).and_then(|b| b.fear);
        let mut m = a.fear_move.take().filter(|m| m.stamp == stamp).unwrap_or_else(|| Movement {
            stamp,
            tiles: reachable_tiles(&self.grid, a, stamp),
            ..Movement::default()
        });
        let fly = a.enemy.as_ref().is_some_and(|d| d.flying);
        if !m.path.is_empty()
            && (m.grid_version != self.grid.version || m.last != a.position())
            && !m.plan(&self.grid, a, fly)
        {
            m.path.clear();
        }
        let route = &mut a.route;
        if let Some(Leg::Wait(time)) = route.legs.get(route.leg) {
            let left = route.wait.get_or_insert(*time);
            *left -= dt;
            if *left <= 1e-9 {
                route.wait = None;
                route.leg += 1;
            }
        }
        route.path.clear();
        a.moving = false;
        let mut dist = (a.s.speed * 0.5) * dt; // 0.5 tiles per second for each point of move speed
        for _ in 0..8 {
            if dist <= 1e-9 {
                break;
            }
            if m.next >= m.path.len() {
                m.pick(&self.grid, a, &mut self.rng, fly);
            }
            let (x, y) = m.path[m.next];
            let (dx, dy) = (x - a.x, y - a.y);
            let d = hypot(dx, dy);
            a.moving |= d > 1e-9;
            if d <= dist {
                a.place(x, y);
                dist -= d;
                m.next += 1;
            } else {
                a.place(a.x + (dx / d) * dist, a.y + (dy / d) * dist);
                dist = 0.;
            }
        }
        m.last = a.position();
        a.fear_move = Some(m);
    }
}
