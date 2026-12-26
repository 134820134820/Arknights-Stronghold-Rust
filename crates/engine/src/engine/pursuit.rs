// Four-way ground movement for allied mobile summons.
use super::*;
use std::cell::Cell;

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
    trace: Option<Trace>,
}
/// Search timer for the highest-hatred enemy; the active path holds the chosen target.
#[derive(Debug)]
struct Trace {
    search_at: f64,
}
/// Seconds between target searches.
const TRACE_SEARCH_PERIOD: f64 = 1.;
#[derive(Debug)]
struct Path {
    tiles: Vec<Tile>,
    index: usize,
    first_vertical: bool,
    target: Option<usize>,
    version: u32,
}

fn reachable(e: &Actor, x: f64, y: f64, radius: f64) -> bool {
    e.overlaps_circle(x, y, radius)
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
    let (tiles, target) = grid.first_ground_path(start, goal)?;
    let first = tiles.get(1);
    Some(Path {
        index: usize::from(first.is_some()),
        first_vertical: first.is_some_and(|t| t.0 != start.0),
        tiles,
        target,
        version: grid.version,
    })
}

// Taunt tier first, then the enemy closest to its exit.
fn enemy_hatred(taunt: f64, distance: f64) -> f64 {
    const TAUNT_GAP: f64 = 1e8;
    taunt * TAUNT_GAP - distance.clamp(-TAUNT_GAP, TAUNT_GAP)
}

impl Battle {
    pub(crate) fn enemy_hatred(&self, j: usize) -> f64 {
        enemy_hatred(self.actors[j].s.taunt, self.remaining(j))
    }
}

impl Trace {
    fn search(
        &mut self,
        now: f64,
        grid: &Grid,
        start: Tile,
        current: &mut Option<Path>,
        select: impl FnOnce() -> Option<(usize, Tile)>,
    ) {
        if current.is_some() && now + EPS < self.search_at {
            return;
        }
        let Some((j, goal)) = select() else {
            self.reset(now, current);
            return;
        };
        let same_target = current.as_ref().is_some_and(|r| r.target == Some(j));
        // The path endpoint is the registered trace tile. Tracking the same target does not restart the timer.
        if same_target && current.as_ref().and_then(|r| r.tiles.last()) == Some(&goal) {
            return;
        }
        if let Some(path) = route(grid, start, |tile| (tile == goal).then_some(Some(j))) {
            *current = Some(path);
            if !same_target {
                self.search_at = now + TRACE_SEARCH_PERIOD;
            }
        } else {
            // Keep any usable old route; a failed registration is eligible for search next tick.
            self.search_at = now;
        }
    }

    fn reset(&mut self, now: f64, current: &mut Option<Path>) {
        *current = None;
        self.search_at = now;
    }
}

impl Actor {
    pub(super) fn pursuit_distance(&self) -> f64 {
        let Some(path) = self.pursuit.as_ref().and_then(|p| p.route.as_ref()) else {
            return 0.;
        };
        let Some(&(r, c)) = path.tiles.get(path.index) else {
            return 0.;
        };
        // The cursor follows adjacent four-way tiles; only the first segment is partially walked.
        (self.x - f64::from(c)).abs()
            + (self.y - f64::from(r)).abs()
            + (path.tiles.len() - path.index - 1) as f64
    }
}

impl Battle {
    /// A pursuing summon's other form: its reach, its block and what else its attack changes. The attack under way
    /// is cut off and the new form's is ready at once.
    pub fn set_pursuit_form(
        &mut self,
        i: usize,
        range: f64,
        block: f64,
        change: impl FnOnce(&mut UnitContent),
    ) {
        self.interrupt_attack_for_skill(i);
        let a = &mut self.actors[i];
        if let Some(pursuit) = &mut a.pursuit {
            pursuit.range = range;
        }
        if let Some(unit) = &mut a.op {
            change(Rc::make_mut(unit));
        }
        a.base.block = block;
        a.recalc();
        a.reset_attack_cooldown();
    }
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
            trace: None,
        });
        Ok(targets)
    }

    /// Make a pursuing summon trace the enemy with the highest hatred, ordered by taunt and then by least
    /// remaining route distance, so a leader standing at its route's end is traced first. It walks to that
    /// enemy's root tile and searches again every second. Being within attack range does not count as
    /// arriving.
    pub fn trace_front_enemy(&mut self, i: usize) -> SimResult<()> {
        let now = self.time();
        let Some(p) = self.actors.get_mut(i).and_then(|a| a.pursuit.as_mut()) else {
            return Err("unknown pursuing summon".into());
        };
        p.trace = Some(Trace { search_at: now });
        Ok(())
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
        // Ally targets are left out only while the birth tile is focused.
        if include_ally_targets {
            candidates.extend(self.ally_targets_in_keys(i, &a.range_keys));
        }
        candidates.truncate(profile.max_targets.max(1));
        Some(candidates)
    }

    fn tick_pursuit(&mut self, i: usize) {
        let mut p = self.actors[i].pursuit.take().unwrap();
        let has_enemies = self.field_foes().next().is_some();
        if Some(has_enemies) != p.had_enemies {
            p.had_enemies = Some(has_enemies);
            p.idle = (!has_enemies).then(|| self.actors[i].tile());
            p.route = None;
        }
        let local = self.pursuit_local(i, &p);
        let a = &self.actors[i];
        if !(a.hidden
            || a.flag(Flag::Stun)
            || a.flag(Flag::NoMove)
            || a.is_blocking()
            || a.cast_open.is_some()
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
        let aim = self.base_aim(i);
        let a = &self.actors[i];
        let to_tile_only = p.trace.is_some() && p.idle.is_none();
        if let Some(trace) = p.trace.as_mut().filter(|_| p.idle.is_none()) {
            if p.route.as_ref().is_some_and(|r| {
                r.version != self.grid.version
                    || r.target.is_some_and(|j| !self.can_target_enemy(j, aim))
            }) {
                p.route = None;
            }
            trace.search(self.time(), &self.grid, a.tile(), &mut p.route, || {
                self.field_foes()
                    .map(|(j, _)| j)
                    .filter(|&j| self.can_target_enemy(j, aim))
                    .map(|j| (j, enemy_hatred(self.actors[j].s.taunt, self.remaining(j))))
                    .max_by(|(j, a), (k, b)| a.total_cmp(b).then(k.cmp(j)))
                    .map(|(j, _)| (j, self.actors[j].tile()))
            });
        } else {
            // Selectability is checked before attack radius. Only a route rebuild needs a full target list:
            // during an ordinary step the first reachable foe or the existing destination suffices.
            let targets = || {
                self.field_foes()
                    .filter(|&(j, _)| self.can_target_enemy(j, aim))
            };
            let mut any = false;
            for (_, foe) in targets() {
                any = true;
                if reachable(foe, a.x, a.y, p.range) {
                    p.route = None;
                    return;
                }
            }
            if !any && p.idle.is_none() {
                return;
            }
            let idle = p.idle;
            let current = p.route.as_ref().is_some_and(|r| {
                let end = *r.tiles.last().unwrap();
                r.version == self.grid.version
                    && match r.target {
                        Some(j) => {
                            self.can_target_enemy(j, aim)
                                && reaches_from_tile(&self.actors[j], end, p.range)
                        }
                        None => idle == Some(end),
                    }
            });
            if !current {
                let targets: Vec<_> = targets().map(|(j, _)| j).collect();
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
        }
        let Some(r) = p.route.as_mut() else {
            return;
        };
        let mut budget = a.s.speed * 0.5 * self.dt();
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
                if to_tile_only {
                    break;
                }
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
        if to_tile_only && r.index == r.tiles.len() {
            p.trace.as_mut().unwrap().reset(self.time(), &mut p.route);
        }
        self.actors[i].set_position((x, y));
        if self.actors[i].tile() != start {
            self.refresh_range(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hatred_precedes_distance_and_ties_keep_the_earlier_candidate() {
        let candidates = [(1, 0., 0.), (2, 1., 10.), (3, 1., 3.), (4, 1., 3.)];
        let winner = candidates
            .into_iter()
            .map(|(id, taunt, distance)| (id, enemy_hatred(taunt, distance)))
            .max_by(|(i, a), (j, b)| a.total_cmp(b).then(j.cmp(i)));
        assert_eq!(winner, Some((3, 100_000_000. - 3.)));
    }

    #[test]
    fn trace_retries_next_tick_and_only_switching_target_restarts_the_timer() {
        let rect = json!({"r0":0,"r1":2,"c0":0,"c1":2});
        let mut grid = Grid::new(&rect, &json!(vec![3; 19 * 21])).unwrap();
        grid.set_crate((0, 1), true);
        let mut trace = Trace { search_at: 0. };
        let mut path = None;
        let start = (0, 0);
        trace.search(0., &grid, start, &mut path, || Some((20, (0, 1))));
        assert!(path.is_none());
        trace.search(Frame::FIELD.seconds, &grid, start, &mut path, || {
            Some((30, (1, 0)))
        });
        assert_eq!(path.as_ref().unwrap().target, Some(30));
        trace.search(2. * Frame::FIELD.seconds, &grid, start, &mut path, || {
            panic!("new target is on cooldown")
        });

        let due = 1. + Frame::FIELD.seconds;
        trace.search(due, &grid, start, &mut path, || Some((30, (1, 0))));
        trace.search(due + Frame::FIELD.seconds, &grid, start, &mut path, || {
            Some((30, (1, 1)))
        });
        assert_eq!(path.as_ref().unwrap().tiles.last(), Some(&(1, 1)));
        trace.search(
            due + 2. * Frame::FIELD.seconds,
            &grid,
            start,
            &mut path,
            || Some((30, (0, 1))),
        );
        assert_eq!(path.as_ref().unwrap().tiles.last(), Some(&(1, 1)));
        trace.search(
            due + 3. * Frame::FIELD.seconds,
            &grid,
            start,
            &mut path,
            || Some((20, (0, 1))),
        );
        assert_eq!(path.as_ref().unwrap().target, Some(30));
        trace.search(
            due + 4. * Frame::FIELD.seconds,
            &grid,
            start,
            &mut path,
            || None,
        );
        assert!(path.is_none());
        trace.search(
            due + 5. * Frame::FIELD.seconds,
            &grid,
            start,
            &mut path,
            || Some((40, (1, 2))),
        );
        assert_eq!(path.as_ref().unwrap().target, Some(40));
        trace.reset(due + 6. * Frame::FIELD.seconds, &mut path);
        trace.search(
            due + 7. * Frame::FIELD.seconds,
            &grid,
            start,
            &mut path,
            || Some((50, (2, 1))),
        );
        assert_eq!(path.unwrap().target, Some(50));
    }

    #[test]
    fn ground_route_ties_and_obstacle_revisions_are_stable() {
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
