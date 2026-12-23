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
        let actor = &mut self.actors[i];
        let start = actor.tile();
        let flying = actor.enemy.as_ref().is_some_and(|e| e.flying);
        actor.moving = false;
        let Some(a) = actor.fields.content.get_mut::<AttractPath>() else {
            return;
        };
        if a.version != self.grid.version || a.last != Some((actor.fields.x, actor.fields.y)) {
            a.path = if flying {
                vec![a.goal]
            } else {
                let mut path = self.grid.field_path(start, a.goal);
                let at_start = (actor.fields.x - f64::from(start.1)).abs() < 1e-6
                    && (actor.fields.y - f64::from(start.0)).abs() < 1e-6;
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
        let mut distance = actor.fields.s.speed * 0.5 * DT;
        while distance > 1e-9 {
            let Some(&(r, c)) = a.path.get(a.next) else {
                break;
            };
            actor.moving = true;
            let (dx, dy) = (c as f64 - actor.fields.x, r as f64 - actor.fields.y);
            let d = hypot(dx, dy);
            if d <= distance {
                actor.fields.x = c as f64;
                actor.fields.y = r as f64;
                distance -= d;
                a.next += 1;
            } else {
                actor.fields.x += (dx / d) * distance;
                actor.fields.y += (dy / d) * distance;
                distance = 0.;
            }
            actor.route.path.clear();
        }
        a.last = Some((actor.fields.x, actor.fields.y));
    }
}
