// Attraction moves the unit toward its assigned point.
use super::*;

#[derive(Debug)]
struct AttractPath {
    goal: Tile,
    path: Vec<Tile>,
    next: usize,
    last: Option<(f64, f64)>,
    version: u32,
}

impl Battle {
    /// Where the source draws an enemy: its own tile if one can walk there, else the walkable low tile beside it that
    /// is nearest to the enemy and within its reach. With none, the enemy stays where it is.
    pub fn attract_tile(&self, source: usize, target: usize) -> Tile {
        let (r, c) = self.actors[source].tile();
        if self.grid.passable((r, c)) {
            return (r, c);
        }
        let enemy = &self.actors[target];
        let from = enemy.tile();
        let flying = enemy.enemy.as_ref().is_some_and(|e| e.flying);
        let distance = |p: &Tile| (f64::from(p.1) - enemy.x).powi(2) + (f64::from(p.0) - enemy.y).powi(2);
        [(r + 1, c), (r, c - 1), (r, c + 1), (r - 1, c)]
            .into_iter()
            .filter(|&p| self.grid.passable(p) && self.grid.terrain_low(p) && !self.grid.is_goal(p))
            .filter(|&p| flying || !self.grid.field_path(from, p).is_empty())
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .unwrap_or(from)
    }

    pub(super) fn move_attracted(&mut self, i: usize) {
        let dt = self.dt();
        let actor = &mut self.actors[i];
        let start = actor.tile();
        let flying = actor.enemy.as_ref().is_some_and(|e| e.flying);
        actor.moving = false;
        let (mut x, mut y) = actor.position();
        // The newest active attraction determines the destination.
        let Some((r, c)) = actor.fields.buffs.iter().filter(|b| b.lure.is_some()).max_by_key(|b| b.seq).and_then(|b| b.lure) else {
            return;
        };
        let [r0, r1, c0, c1] = self.grid.rect;
        let goal = (r.clamp(r0, r1), c.clamp(c0, c1));
        if actor.fields.content.get::<AttractPath>().is_none_or(|a| a.goal != goal) {
            actor.fields.content.insert(AttractPath { goal, path: vec![], next: 0, last: None, version: 0 });
        }
        let a = actor.fields.content.get_mut::<AttractPath>().unwrap();
        if a.version != self.grid.version || a.last != Some((x, y)) {
            a.path = if flying {
                vec![a.goal]
            } else {
                let mut path = self.grid.field_path(start, a.goal);
                let at_start = (x - f64::from(start.1)).abs() < 1e-6
                    && (y - f64::from(start.0)).abs() < 1e-6;
                if path.is_empty() {
                    path.push(start);
                } else if at_start && start == a.goal {
                    // The start waypoint is dropped even when it is the entire path.
                    path.clear();
                } else if !at_start && path.first() != Some(&start) {
                    path.insert(0, start);
                }
                path
            };
            a.next = 0;
            a.version = self.grid.version;
        }
        let mut distance = actor.fields.s.speed * 0.5 * dt;
        while distance > 1e-9 {
            let Some(&(r, c)) = a.path.get(a.next) else {
                break;
            };
            actor.moving = true;
            let (dx, dy) = (c as f64 - x, r as f64 - y);
            let d = hypot(dx, dy);
            if d <= distance {
                (x, y) = (c as f64, r as f64);
                distance -= d;
                a.next += 1;
            } else {
                x += (dx / d) * distance;
                y += (dy / d) * distance;
                distance = 0.;
            }
            actor.route.path.clear();
        }
        a.last = Some((x, y));
        actor.place(x, y);
    }
}
