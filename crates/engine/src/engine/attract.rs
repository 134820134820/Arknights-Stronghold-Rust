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
    pub(super) fn set_attract_point(
        &mut self,
        target: usize,
        point: Option<Tile>,
        source: Option<usize>,
    ) {
        let Some((r, c)) = point.or_else(|| source.map(|i| self.actors[i].tile())) else {
            return;
        };
        let [r0, r1, c0, c1] = self.grid.rect;
        self.actors[target].fields.content.insert(AttractPath {
            goal: (r.clamp(r0, r1), c.clamp(c0, c1)),
            path: vec![],
            next: 0,
            last: None,
            version: 0,
        });
    }

    pub(super) fn move_attracted(&mut self, i: usize) {
        let dt = self.dt();
        let actor = &mut self.actors[i];
        let start = actor.tile();
        let flying = actor.enemy.as_ref().is_some_and(|e| e.flying);
        actor.moving = false;
        let (mut x, mut y) = actor.position();
        let Some(a) = actor.fields.content.get_mut::<AttractPath>() else {
            return;
        };
        if a.version != self.grid.version || a.last != Some((x, y)) {
            a.path = if flying {
                vec![a.goal]
            } else {
                let mut path = self.grid.field_path(start, a.goal);
                let at_start = (x - f64::from(start.1)).abs() < 1e-6
                    && (y - f64::from(start.0)).abs() < 1e-6;
                if path.is_empty() {
                    path.push(a.goal);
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
