use super::*;
use std::{cell::Cell, collections::VecDeque};

const EPS: f64 = 1e-9;
#[derive(Debug)]
pub(super) struct Pursuit {
    pub(super) tick: hooks::Subscription,
    range: f64,
    strict: bool,
    birth: Tile,
    local: Cell<bool>,
    had_enemies: Option<bool>,
    idle: Option<Tile>,
    route: Option<Path>,
}
#[derive(Debug)]
struct Path {
    tiles: Vec<Tile>,
    index: usize,
    first_vertical: bool,
    target: Option<usize>,
    version: u32,
}

fn reachable(e: &Actor, x: f64, y: f64, radius: f64) -> bool {
    let collider = if e.enemy_shape().is_some() { 0. } else { 0.1 };
    e.body_distance(x, y) <= radius + collider + EPS
}

fn attack_point(e: &Actor, (r, c): Tile) -> (f64, f64) {
    let (x, y) = (f64::from(c), f64::from(r));
    let (tx, ty) = e.enemy_shape().map_or((e.x, e.y), |a| {
        let [x0, x1, y0, y1] = a.bounds(e.x, e.y);
        (x.clamp(x0, x1), y.clamp(y0, y1))
    });
    (
        tx.clamp(x - 0.5 + 1e-6, x + 0.5 - 1e-6),
        ty.clamp(y - 0.5 + 1e-6, y + 0.5 - 1e-6),
    )
}

fn reaches_from_tile(e: &Actor, tile: Tile, range: f64) -> bool {
    let (x, y) = attack_point(e, tile);
    reachable(e, x, y, range)
}

fn route(grid: &Grid, start: Tile, goal: impl Fn(Tile) -> Option<Option<usize>>) -> Option<Path> {
    if !grid.ground_passable(start) {
        return None;
    }
    let mut prev = std::collections::HashMap::from([(start, start)]);
    let mut q = VecDeque::from([start]);
    while let Some(p) = q.pop_front() {
        if let Some(target) = goal(p) {
            let mut tiles = vec![p];
            let mut t = p;
            while t != start {
                t = prev[&t];
                tiles.push(t);
            }
            tiles.reverse();
            let first = tiles.get(1);
            return Some(Path {
                index: usize::from(first.is_some()),
                first_vertical: first.is_some_and(|t| t.0 != start.0),
                tiles,
                target,
                version: grid.version,
            });
        }
        for (dr, dc) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
            let next = (p.0 + dr, p.1 + dc);
            if grid.inside(next) && grid.ground_passable(next) && !prev.contains_key(&next) {
                prev.insert(next, p);
                q.push_back(next);
            }
        }
    }
    None
}

impl Battle {
    /// Attach the pursuit profile immediately after spawning a mobile token. Returns its birth targets.
    pub fn start_pursuit(
        &mut self,
        i: usize,
        range: f64,
        speed: f64,
        strict_range: bool,
        capture_birth: bool,
    ) -> SimResult<Vec<usize>> {
        let Some(u) = self.actors.get(i) else {
            return Err("unknown pursuing summon".into());
        };
        if !u.mobile_summon()
            || !u.alive
            || u.pursuit.is_some()
            || !range.is_finite()
            || range < 0.
            || !speed.is_finite()
            || speed < 0.
        {
            return Err("invalid pursuing summon or profile".into());
        }
        let birth = u.tile();
        let targets = if capture_birth {
            self.pursuit_near(i, range, Some(birth))
        } else {
            Vec::new()
        };
        // A summon created during a tick event joins the next tick's listener snapshot.
        let tick = self.hooks.on_tick.on_owned(i, 0, false, |b, _| {
            let owner = b.hook_owner().unwrap();
            if b.actors[owner].alive {
                b.tick_pursuit(owner);
            }
        });
        let u = &mut self.actors[i];
        u.base.speed = speed;
        u.recalc();
        u.pursuit = Some(Pursuit {
            tick,
            range,
            strict: strict_range,
            birth,
            local: Cell::new(!targets.is_empty()),
            had_enemies: None,
            idle: None,
            route: None,
        });
        if !targets.is_empty() {
            self.birth_block(i, &targets);
        }
        Ok(targets)
    }

    fn pursuit_near(&self, i: usize, range: f64, tile: Option<Tile>) -> Vec<usize> {
        let a = &self.actors[i];
        let (x, y) = tile.map_or((a.x, a.y), |(r, c)| (c as f64, r as f64));
        let mut targets = self.collider_targets((x, y), range, self.base_aim(i));
        if let Some(tile) = tile {
            targets.retain(|&j| self.actors[j].body_tile_reach(tile) == 0);
        }
        targets
    }

    fn pursuit_local(&self, i: usize, p: &Pursuit) -> Option<Vec<usize>> {
        if !p.local.get() {
            return None;
        }
        let list = self.pursuit_near(i, p.range, Some(p.birth));
        if list.is_empty() {
            p.local.set(false);
            None
        } else {
            Some(list)
        }
    }

    pub(super) fn pursuit_targets(&self, i: usize) -> Option<Vec<usize>> {
        let a = &self.actors[i];
        let p = a.pursuit.as_ref()?;
        let local = self.pursuit_local(i, p);
        let include_ally_targets = local.is_none();
        let mut candidates = local.unwrap_or_else(|| {
            let mut list = self.pursuit_near(i, p.range, None);
            if !p.strict {
                for j in self.blocked_targets(i, self.base_aim(i)) {
                    if !list.contains(&j) {
                        list.push(j);
                    }
                }
            }
            list
        });
        let profile = &a.op.as_ref()?.profile;
        self.sort_enemy_targets(i, &mut candidates, profile.priority);
        if include_ally_targets {
            candidates.extend(self.ally_targets_in_keys(i, &a.range_keys));
        }
        candidates.truncate(profile.max_targets.max(1));
        Some(candidates)
    }

    fn birth_block(&mut self, i: usize, targets: &[usize]) {
        let u = &self.actors[i];
        let mut best = None;
        let mut min = f64::INFINITY;
        for &j in targets {
            let e = &self.actors[j];
            let flying = e.is_flying();
            if e.blocker.is_some()
                || [Flag::Unblockable, Flag::Levitate, Flag::Fear, Flag::Sleep]
                    .iter()
                    .any(|&f| e.flag(f))
                || !self.blocker_for(i, j, flying)
            {
                continue;
            }
            let d = Self::block_contact_distance(e, u, flying);
            if d < min {
                min = d;
                best = Some(j);
            }
        }
        if let Some(j) = best {
            self.actors[j].fields.blocker = Some(i);
            self.actors[i].held.push(j);
            self.on_blocked(i, j);
        }
    }

    fn tick_pursuit(&mut self, i: usize) {
        let mut p = self.actors[i].pursuit.take().unwrap();
        let has_enemies = self.actors.iter().any(|a| a.is_enemy() && a.alive);
        if Some(has_enemies) != p.had_enemies {
            p.had_enemies = Some(has_enemies);
            p.idle = (!has_enemies).then(|| self.actors[i].tile());
            p.route = None;
        }
        let local = self.pursuit_local(i, &p);
        if let Some(list) = &local {
            self.birth_block(i, list);
        }
        let a = &self.actors[i];
        if !(a.hidden
            || a.flag(Flag::Stun)
            || a.flag(Flag::NoMove)
            || a.is_blocking()
            || a.s.speed <= 0.
            || self.time() - a.last_attack_at < 0.35 - EPS)
        {
            if local.is_some() {
                p.route = None;
            } else {
                self.pursuit_walk(i, &mut p);
            }
        }
        self.actors[i].pursuit = Some(p);
    }

    fn pursuit_walk(&mut self, i: usize, p: &mut Pursuit) {
        let a = &self.actors[i];
        let aim = self.base_aim(i);
        let targets = (0..self.actors.len())
            .filter(|&j| self.can_target_enemy(j, aim))
            .collect::<Vec<_>>();
        if targets
            .iter()
            .any(|&j| reachable(&self.actors[j], a.x, a.y, p.range))
        {
            p.route = None;
            return;
        }
        if targets.is_empty() && p.idle.is_none() {
            return;
        }
        let idle = p.idle;
        let current = p.route.as_ref().is_some_and(|r| {
            let end = *r.tiles.last().unwrap();
            r.version == self.grid.version
                && match r.target {
                    Some(j) => {
                        targets.contains(&j) && reaches_from_tile(&self.actors[j], end, p.range)
                    }
                    None => idle == Some(end),
                }
        });
        if !current {
            p.route = route(&self.grid, a.tile(), |tile| {
                if let Some(t) = idle {
                    return (t == tile).then_some(None);
                }
                targets
                    .iter()
                    .rev()
                    .find(|&&j| reaches_from_tile(&self.actors[j], tile, p.range))
                    .map(|&j| Some(j))
            });
        }
        let Some(r) = p.route.as_mut() else {
            return;
        };
        let mut budget = a.s.speed * 0.5 * DT;
        let start = a.tile();
        let (mut x, mut y) = (a.x, a.y);
        while budget > EPS {
            let (dx, dy, distance) = if let Some(&(row, col)) = r.tiles.get(r.index) {
                let (dx, dy) = (col as f64 - x, row as f64 - y);
                let sx = if r.first_vertical && dy.abs() > EPS || dx.abs() <= EPS {
                    0.
                } else {
                    dx
                };
                let sy = if sx == 0. { dy } else { 0. };
                let dist = sx.abs() + sy.abs();
                if dist <= EPS {
                    r.index += 1;
                    r.first_vertical = false;
                    continue;
                }
                (
                    sx.signum() * f64::from(sx != 0.),
                    sy.signum() * f64::from(sy != 0.),
                    dist,
                )
            } else {
                let Some(j) = r.target else {
                    break;
                };
                let e = &self.actors[j];
                if reachable(e, x, y, p.range) {
                    break;
                }
                let (tx, ty) = attack_point(e, *r.tiles.last().unwrap());
                let dist = hypot(tx - x, ty - y);
                if dist <= EPS {
                    break;
                }
                ((tx - x) / dist, (ty - y) / dist, dist)
            };
            let step = budget.min(distance);
            x += dx * step;
            y += dy * step;
            budget -= step;
            if r.index < r.tiles.len()
                && (x - r.tiles[r.index].1 as f64).abs() <= EPS
                && (y - r.tiles[r.index].0 as f64).abs() <= EPS
            {
                r.index += 1;
                r.first_vertical = false;
            }
        }
        self.actors[i].fields.x = x;
        self.actors[i].fields.y = y;
        if self.actors[i].tile() != start {
            self.refresh_range(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ground_route_ties_and_obstacle_revisions_follow_the_reference() {
        let rect = json!({"r0":0,"r1":2,"c0":0,"c1":2});
        let mut grid = Grid::new(&rect, &json!(vec![3; 19 * 21])).unwrap();
        let start = (0, 0);
        let goal = |p| (p == (1, 1)).then_some(Some(7));
        let path = route(&grid, start, goal).unwrap();
        assert_eq!(path.tiles, [(0, 0), (1, 0), (1, 1)]);
        assert!(path.first_vertical);
        grid.set_crate((1, 0), true);
        let revised = route(&grid, start, goal).unwrap();
        assert_ne!(path.version, revised.version);
        assert_eq!(revised.tiles, [(0, 0), (0, 1), (1, 1)]);
        assert!(!revised.first_vertical);
        grid.set_crate((0, 1), true);
        assert!(route(&grid, start, goal).is_none());
    }
}
