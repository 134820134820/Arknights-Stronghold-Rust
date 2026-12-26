use super::*;

// Each force level gives a projectile distance, an effect distance and the unbalance window.
const PUSH: [[f64; 3]; 6] = [
    [0.12, 0.085, 0.2],
    [0.44, 0.374, 0.4],
    [1.7, 1.562, 0.8],
    [2.14, 1.987, 0.9],
    [2.96, 2.773, 32. / 30.],
    [3.53, 3.331, 35. / 30.],
];

/// How a push chooses its axis and applies the close-range and angle penalties.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PushDirection {
    Away,
    Inward,
    Facing,
    FixedFacing,
    FixedAngle,
}

fn forward(dir: &str) -> (f64, f64) {
    match dir {
        "UP" => (0., 1.),
        "DOWN" => (0., -1.),
        "LEFT" => (-1., 0.),
        _ => (1., 0.),
    }
}

impl Actor {
    pub fn clear_unbalance(&mut self) {
        self.unbalance_until = f64::NEG_INFINITY;
    }

    /// Apply the ordinary attribute layers to weight
    /// without a lower bound. Losing one weight level
    /// can take a weight-zero unit to minus one.
    pub fn mass(&self) -> f64 {
        let base = self.enemy.as_ref().map_or(0., |e| e.mass_level);
        ((base + self.add(Attr::MassFlat)) * (1. + self.add(Attr::MassPct)).max(0.)
            + self.add(Attr::MassFinal))
            * self.mul(Attr::MassMul)
    }
}

impl Battle {
    fn hold_unbalanced(&mut self, i: usize, duration: f64) {
        let until = self.time() + duration;
        let a = &mut self.actors[i];
        a.unbalance_until = a.unbalance_until.max(until);
        a.stand = f64::NEG_INFINITY;
        a.held_turns = 0;
    }

    fn slide(&mut self, i: usize, dx: f64, dy: f64, distance: f64) -> f64 {
        let len = hypot(dx, dy);
        if len == 0. {
            return 0.;
        }
        let (ux, uy) = (dx / len, dy / len);
        let a = &mut self.actors[i];
        let flying = a.enemy.as_ref().unwrap().flying;
        let mut moved = 0.;
        let limit = distance.min(2. * targeting::COLS as f64);
        while moved + 1e-9 < limit {
            let step = (limit - moved).min(0.1);
            let (x, y) = (a.x + ux * step, a.y + uy * step);
            let tile = (crate::math::floor_to_i32(y + 0.5), crate::math::floor_to_i32(x + 0.5));
            if !(if flying {
                self.grid.inside(tile)
            } else {
                self.grid.ground_passable(tile)
            }) {
                break;
            }
            a.place(x, y);
            moved += step;
        }
        if moved > 0. {
            a.route.path.clear();
            a.stand = f64::NEG_INFINITY;
            a.held_turns = 0;
            self.unblock(i);
        }
        moved
    }

    pub(super) fn wild_mane_push(&mut self, source: usize, target: usize, force: f64) {
        let a = &self.actors[source];
        let e = &self.actors[target];
        let (dx, dy) = forward(&a.dir);
        let behind = (e.x - a.x) * dx + (e.y - a.y) * dy < 0.;
        self.push_enemy(source, target, force, PushDirection::Facing, behind);
    }

    /// Indices address the battle's actors. A successful slide releases its blocker and invalidates its route.
    pub fn push_enemy(
        &mut self,
        source: usize,
        target: usize,
        force: f64,
        direction: PushDirection,
        effect: bool,
    ) -> f64 {
        let (Some(a), Some(e)) = (self.actors.get(source), self.actors.get(target)) else {
            return 0.;
        };
        let Some(def) = &e.enemy else { return 0. };
        if !e.alive || e.flag(Flag::NoDisplace) || !force.is_finite() {
            return 0.;
        }
        let mut level = (force + 0.5).floor() - e.mass();
        if def.static_body {
            if level >= -2. {
                self.hold_unbalanced(target, 0.1);
            }
            return 0.;
        }
        let (mut dx, mut dy) = forward(&a.dir);
        let (vx, vy) = (e.x - a.x, e.y - a.y);
        let dot = vx * dx + vy * dy;
        let d = hypot(vx, vy);
        let radial = matches!(direction, PushDirection::Away | PushDirection::Inward);
        if radial
            || (direction != PushDirection::FixedFacing
                && (d < 0.25
                    || (direction != PushDirection::FixedAngle
                        && dot < d * std::f64::consts::FRAC_1_SQRT_2)))
        {
            if !radial {
                level -= 2.;
            }
            if d > 1e-6 {
                dx = vx / d;
                dy = vy / d;
            } else if direction == PushDirection::Inward {
                return 0.;
            }
        }
        let row = (crate::math::floor_to_i32(level + 0.5)).min(3);
        if row < -2 {
            return 0.;
        }
        let table = PUSH[(row + 2) as usize];
        let distance = table[usize::from(effect)];
        if direction == PushDirection::Inward {
            // A pull applies its full push force toward the source: a target close to it is thrown past to the far side.
            dx = -dx;
            dy = -dy;
        }
        let moved = self.slide(target, dx, dy, distance);
        self.hold_unbalanced(target, if moved > 0. { table[2] } else { 0.1 });
        moved
    }

    /// Pull toward a point, stopping at the first intersection with the specified circle.
    pub fn pull_enemy(
        &mut self,
        target: usize,
        force: f64,
        to: (f64, f64),
        center: (f64, f64),
        stop: f64,
    ) -> f64 {
        let Some(e) = self.actors.get(target) else {
            return 0.;
        };
        let Some(def) = &e.enemy else {
            return 0.;
        };
        if !e.alive
            || e.flag(Flag::NoDisplace)
            || ![force, to.0, to.1, center.0, center.1, stop]
                .iter()
                .all(|v| v.is_finite())
        {
            return 0.;
        }
        let level = (force + 0.5).floor() - e.mass();
        let row = crate::math::floor_to_i32(level + 0.5);
        if row < -2 {
            return 0.;
        }
        let hold = if row < -1 { 0.5 } else { 1. };
        let (dx, dy) = (to.0 - e.x, to.1 - e.y);
        let d = hypot(dx, dy);
        if def.static_body || d <= 1e-6 {
            if !def.static_body || level >= -2. {
                self.hold_unbalanced(target, hold);
            }
            return 0.;
        }
        let (ux, uy) = (dx / d, dy / d);
        let (wx, wy) = (e.x - center.0, e.y - center.1);
        let wu = wx * ux + wy * uy;
        let w2 = wx * wx + wy * wy;
        let radius2 = stop.max(0.) * stop.max(0.);
        let mut distance = d;
        if w2 <= radius2 {
            distance = 0.;
        } else {
            let disc = wu * wu - w2 + radius2;
            if disc >= 0. {
                let first = -wu - disc.sqrt();
                if first >= 0. {
                    distance = distance.min(first);
                }
            }
        }
        if level < 0. {
            distance = distance.min(if level == -1. { 0.35 * d } else { 0.03 });
        }
        let moved = if distance > 1e-6 {
            self.slide(target, ux, uy, distance)
        } else {
            0.
        };
        self.hold_unbalanced(target, hold);
        moved
    }

    /// A hook, chain or net that reached its target lets go: the unit that threw it searches for enemies to
    /// block at once. Pulls made by a skill itself do not search.
    pub fn release_hook(&mut self, source: usize, target: usize) {
        if self.actors[target].alive {
            self.search_blockees(source);
        }
    }

    /// Hook pull to half a tile ahead of the operator, stopping at the contact radius.
    pub fn pull_to_front(&mut self, source: usize, target: usize, force: f64) -> f64 {
        let (Some(a), Some(e)) = (self.actors.get(source), self.actors.get(target)) else {
            return 0.;
        };
        if e.blocker == Some(source) {
            return 0.;
        }
        let (dx, dy) = forward(&a.dir);
        self.pull_enemy(
            target,
            force,
            (a.x + dx * 0.5, a.y + dy * 0.5),
            (a.x, a.y),
            0.6708,
        )
    }
}
