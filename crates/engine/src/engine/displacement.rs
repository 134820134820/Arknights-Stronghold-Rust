use super::*;

/// Push impulse by force level relative to weight, from −2 to +3.
const PUSH: [f64; 6] = [100., 200., 400., 450., 530., 580.];
/// Pull acceleration in tiles per second squared for the same weight differences.
const PULL: [f64; 6] = [2., 10., 40., 42., 44., 46.];
const FRICTION: f64 = 9.81 * 0.5;
const SETTLED: f64 = 0.1;
const PROTECTED: f64 = 0.1;
const BODY: [f64; 3] = [0.1, 0.3, 0.1];
/// A pull that has come this near its end stops the enemy.
const REACHED: f64 = 0.05;

/// How a push chooses its axis and applies the close-range and angle penalties.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PushDirection {
    Away,
    Inward,
    Facing,
    FixedFacing,
    FixedAngle,
}

/// An enemy off balance slides under friction and can neither act nor be blocked.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Balance {
    lost: bool,
    velocity: (f64, f64),
    /// What the pulls add to it on the next physics step.
    pull: (f64, f64),
    protected_until: f64,
    /// Pushed since its last turn: friction starts with the turn after the first physics step.
    fresh: bool,
    /// Pulls at work on it: none lets it find its feet.
    pulls: u32,
    against_wall: bool,
    losses: u32,
    recoveries: u32,
}

/// A hook, chain or vortex that draws an enemy to a point.
#[derive(Clone, Copy, Debug)]
pub struct Pull {
    pub force: f64,
    pub to: (f64, f64),
    /// How near `to` it lets the enemy stand still.
    pub reach: f64,
    /// How long the link lasts.
    pub seconds: f64,
    /// Release on reaching the destination.
    pub lets_go: bool,
    /// Stop on contact with the pulling unit.
    pub contact: bool,
    /// Check for blockers when the projectile stops. A two-level weight disadvantage limits the pull to half a second.
    pub thrown: bool,
    pub silenceable: bool,
}

impl Pull {
    pub fn hook(force: f64, to: (f64, f64)) -> Self {
        Self {
            force,
            to,
            reach: REACHED,
            seconds: 1.,
            lets_go: true,
            contact: true,
            thrown: true,
            silenceable: true,
        }
    }
    /// A pull made by an ability or an area: it holds the enemy for its whole length.
    pub fn draw(force: f64, to: (f64, f64), seconds: f64) -> Self {
        Self {
            seconds,
            lets_go: false,
            thrown: false,
            silenceable: false,
            ..Self::hook(force, to)
        }
    }
}

/// A pull at work on an enemy.
#[derive(Clone, Copy, Debug)]
pub(super) struct PullLink {
    pull: Pull,
    source: usize,
    deployment: u32,
    target: usize,
    strength: f64,
    distance: f64,
    turns: u32,
    touched: bool,
    stopped: bool,
}

impl Balance {
    fn slow(&mut self, dt: f64) {
        let (x, y) = self.velocity;
        let speed = hypot(x, y);
        let left = (speed - FRICTION * dt).max(0.);
        self.velocity = if left > 0. { (x * left / speed, y * left / speed) } else { (0., 0.) };
    }

    fn settled(&self, now: f64) -> bool {
        self.pulls == 0
            && hypot(self.velocity.0, self.velocity.1) <= SETTLED
            && now >= self.protected_until - 1e-9
    }
}

pub(super) fn forward(dir: &str) -> (f64, f64) {
    match dir {
        "UP" => (0., 1.),
        "DOWN" => (0., -1.),
        "LEFT" => (-1., 0.),
        _ => (1., 0.),
    }
}

fn parsed_direction(x: f64, y: f64) -> (f64, f64) {
    let best = x.abs().max(y.abs());
    if y == best {
        (0., 1.)
    } else if x == best {
        (1., 0.)
    } else if -y == best {
        (0., -1.)
    } else {
        (-1., 0.)
    }
}

#[test]
fn equal_dots_keep_the_first_direction() {
    assert_eq!(parsed_direction(-1., 1.), forward("UP"));
    assert_eq!(parsed_direction(1., 1.), forward("UP"));
    assert_eq!(parsed_direction(1., -1.), forward("RIGHT"));
    assert_eq!(parsed_direction(-1., -1.), forward("DOWN"));
}

/// The table's row for a level, None under two levels less than the weight.
fn row(level: f64) -> Option<usize> {
    let level = crate::math::floor_to_i32(level + 0.5);
    (level >= -2).then(|| (level.min(3) + 2) as usize)
}

/// Whether a body standing at `(x, y)` reaches a highland tile, `margin` around it included.
fn on_highland(grid: &Grid, (x, y): (f64, f64), margin: f64) -> bool {
    let [half, foot, head] = BODY;
    let tile = |v: f64| crate::math::floor_to_i32(v + 0.5);
    (tile(y - foot - margin)..=tile(y + head + margin)).any(|r| {
        (tile(x - half - margin)..=tile(x + half + margin)).any(|c| grid.terrain_high((r, c)))
    })
}

/// Move a coordinate until the body meets the edge of a highland tile.
fn stop_at(from: f64, step: f64, before: f64, after: f64) -> f64 {
    if step > 0. {
        let edge = (from + after + 0.5).floor() + 0.5;
        from.max(edge - after - 1e-6)
    } else {
        let edge = (from - before + 0.5).ceil() - 0.5;
        from.min(edge + before + 1e-6)
    }
}

impl Actor {
    /// End the unbalance on the spot.
    pub fn clear_unbalance(&mut self) {
        let balance = &mut self.balance;
        if std::mem::take(&mut balance.lost) {
            balance.recoveries += 1;
        }
        balance.velocity = (0., 0.);
        balance.pull = (0., 0.);
        balance.fresh = false;
    }

    /// Off balance: pushed or pulled, and not yet on its feet again.
    pub fn is_unbalanced(&self) -> bool {
        self.balance.lost
    }

    /// Held by a pull still at work.
    pub fn is_pulled(&self) -> bool {
        self.balance.pulls > 0
    }

    /// How often it has lost its balance.
    pub fn balance_losses(&self) -> u32 {
        self.balance.losses
    }

    pub fn balance_recoveries(&self) -> u32 {
        self.balance.recoveries
    }

    pub fn against_highland(&self) -> bool {
        self.balance.against_wall
    }

    /// Apply the ordinary attribute layers to weight
    /// without a lower bound. Losing one weight level
    /// can take a weight-zero unit to minus one.
    pub fn mass(&self) -> f64 {
        let base = self.enemy.as_ref().map_or(0., |e| e.mass_level);
        let value = ((base + self.add(Attr::MassFlat)) * (1. + self.add(Attr::MassPct)).max(0.)
            + self.add(Attr::MassFinal))
            * self.mul(Attr::MassMul);
        value.round_ties_even()
    }
}

impl Battle {
    /// Release the blocker and interrupt the current action on loss of balance.
    fn unbalance(&mut self, i: usize) {
        let protected_until = self.time() + PROTECTED;
        let a = &mut self.actors[i];
        a.balance.protected_until = protected_until;
        if std::mem::replace(&mut a.balance.lost, true) {
            return;
        }
        a.balance.losses += 1;
        a.route.path.clear();
        a.stand = f64::NEG_INFINITY;
        a.held_turns = 0;
        a.moving = false;
        if !self.unbalanced.contains(&i) {
            self.unbalanced.push(i);
        }
        self.unblock(i);
    }

    fn can_unbalance(&self, i: usize) -> bool {
        self.actors.get(i).is_some_and(|e| {
            e.alive && !e.hidden && e.enemy.is_some() && !e.flag(Flag::NoDisplace)
        })
    }

    pub(super) fn balance_turn(&mut self, i: usize) -> bool {
        self.actors[i].balance.against_wall = false;
        if !self.actors[i].balance.lost {
            return false;
        }
        let now = self.time();
        let dt = self.dt();
        let a = &mut self.actors[i];
        if !a.balance.fresh {
            a.balance.slow(dt);
        }
        a.balance.against_wall = !a.flies_route() && on_highland(&self.grid, a.position(), 0.005);
        if a.balance.settled(now) || a.flag(Flag::NoDisplace) || a.flag(Flag::Levitate) {
            a.clear_unbalance();
        }
        a.balance.lost
    }

    /// The physics step at the end of a frame, then the pulls, whose force acts on the next one.
    pub(super) fn displacement_step(&mut self) {
        if self.unbalanced.is_empty() && self.pulls.is_empty() {
            return;
        }
        let mut sliding = std::mem::take(&mut self.unbalanced);
        sliding.retain(|&i| {
            let a = &self.actors[i];
            if a.alive && !a.hidden && a.balance.lost {
                self.slide(i);
            } else {
                self.actors[i].clear_unbalance();
            }
            self.actors[i].balance.lost
        });
        sliding.append(&mut self.unbalanced);
        self.unbalanced = sliding;
        let mut links = std::mem::take(&mut self.pulls);
        links.retain_mut(|link| {
            let goes_on = self.pull_on(link);
            if !goes_on {
                self.let_go(link);
            }
            goes_on
        });
        links.append(&mut self.pulls);
        self.pulls = links;
    }

    fn slide(&mut self, i: usize) {
        let dt = self.dt();
        let a = &mut self.actors[i];
        let balance = &mut a.balance;
        balance.fresh = false;
        let (px, py) = std::mem::take(&mut balance.pull);
        balance.velocity.0 += px * dt;
        balance.velocity.1 += py * dt;
        let (dx, dy) = (balance.velocity.0 * dt, balance.velocity.1 * dt);
        if dx == 0. && dy == 0. || a.enemy.as_ref().is_some_and(|e| e.static_body) {
            a.balance.velocity = (0., 0.);
            return;
        }
        let (x, y) = a.position();
        let root = a.grid_root();
        let (mut tx, mut ty) = (x + dx, y + dy);
        // Highland tiles are the only bodies in the way, and only of who walks.
        if !a.flies_route() && on_highland(&self.grid, (tx, ty), 0.) && !on_highland(&self.grid, (x, y), 0.) {
            if on_highland(&self.grid, (tx, y), 0.) {
                tx = stop_at(x, dx, BODY[0], BODY[0]);
                a.balance.velocity.0 = 0.;
            }
            if on_highland(&self.grid, (tx, ty), 0.) {
                ty = stop_at(y, dy, BODY[1], BODY[2]);
                a.balance.velocity.1 = 0.;
            }
        }
        a.place(tx, ty);
        a.route.path.clear();
        if !self.grid.inside(a.tile()) {
            a.clear_unbalance();
            self.clamp_enemy_position(i);
        }
        if self.actors[i].grid_root() != root {
            self.index_enemy_grid(i);
        }
    }

    fn pull_on(&mut self, link: &mut PullLink) -> bool {
        let a = &self.actors[link.source];
        if link.turns == 0
            || !a.alive
            || a.deployment() != link.deployment
            || link.pull.silenceable && (a.flag(Flag::Stun) || a.flag(Flag::Silence))
            || !self.can_unbalance(link.target)
            || link.touched && !self.actors[link.target].balance.lost
        {
            return false;
        }
        link.turns -= 1;
        let e = &self.actors[link.target];
        let (dx, dy) = (link.pull.to.0 - e.x, link.pull.to.1 - e.y);
        let left = hypot(dx, dy);
        let (sx, sy) = (e.x - a.x, e.y - a.y);
        let there = left <= link.pull.reach || link.pull.contact && sx * sx + sy * sy <= 0.44999037;
        let mut force = link.strength
            * if left > link.distance { 1. } else { (left / link.distance).powi(4) };
        if there {
            force = 0.;
            let balance = &mut self.actors[link.target].balance;
            if !link.stopped && link.touched && balance.pulls == 1 {
                balance.velocity = (0., 0.);
                link.stopped = true;
            }
            if link.pull.lets_go {
                return false;
            }
        }
        if !link.touched {
            link.touched = true;
            self.actors[link.target].balance.pulls += 1;
            self.unbalance(link.target);
        }
        if left > 1e-5 {
            let pull = &mut self.actors[link.target].balance.pull;
            pull.0 += dx / left * force;
            pull.1 += dy / left * force;
        }
        true
    }

    fn let_go(&mut self, link: &PullLink) {
        let now = self.time();
        if link.touched {
            let target = &mut self.actors[link.target];
            target.balance.pulls -= 1;
            if target.balance.lost && target.balance.settled(now) {
                target.clear_unbalance();
            }
        }
        let source = &self.actors[link.source];
        if link.pull.thrown && source.alive && source.deployment() == link.deployment {
            self.search_blockees(link.source);
        }
    }

    /// Take the enemy, put somewhere else, off the pulls at work on it.
    pub(super) fn drop_pulls(&mut self, target: usize) {
        if self.actors[target].balance.pulls > 0 {
            self.pulls.retain(|link| link.target != target);
            self.actors[target].balance.pulls = 0;
        }
    }

    pub(super) fn wild_mane_push(&mut self, source: usize, target: usize, force: f64) {
        let a = &self.actors[source];
        let e = &self.actors[target];
        let (dx, dy) = forward(&a.dir);
        let behind = (e.x - a.x) * dx + (e.y - a.y) * dy < 0.;
        self.push_enemy(source, target, force, PushDirection::Facing, behind);
    }

    /// Apply a push at frame end. Early impulses include friction on the first step.
    pub fn push_enemy(
        &mut self,
        source: usize,
        target: usize,
        force: f64,
        direction: PushDirection,
        effect: bool,
    ) -> bool {
        if !self.can_unbalance(target) || !force.is_finite() {
            return false;
        }
        let (a, e) = (&self.actors[source], &self.actors[target]);
        let mut level = (force + 0.5).floor() - e.mass();
        let (mut dx, mut dy) = forward(&a.dir);
        let (vx, vy) = (e.x - a.x, e.y - a.y);
        let d = hypot(vx, vy);
        let radial = matches!(direction, PushDirection::Away | PushDirection::Inward);
        if radial
            || (direction != PushDirection::FixedFacing
                && (vx * vx + vy * vy <= 0.0625
                    || (direction != PushDirection::FixedAngle
                        && parsed_direction(vx, vy) != (dx, dy))))
        {
            if !radial {
                level -= 2.;
            }
            if d > 1e-6 {
                dx = vx / d;
                dy = vy / d;
            } else if direction == PushDirection::Inward {
                return false;
            }
        }
        let Some(row) = row(level) else { return false };
        let speed = PUSH[row] / if direction == PushDirection::Inward { -100. } else { 100. };
        let dt = self.dt();
        self.unbalance(target);
        let balance = &mut self.actors[target].balance;
        balance.velocity.0 += dx * speed;
        balance.velocity.1 += dy * speed;
        balance.fresh = true;
        if effect {
            balance.slow(dt);
        }
        true
    }

    /// Start pulling at frame end if the force is sufficient for this weight.
    pub fn pull_enemy(&mut self, source: usize, target: usize, pull: Pull) {
        if !self.can_unbalance(target) {
            return;
        }
        let e = &self.actors[target];
        let level = (pull.force + 0.5).floor() - e.mass();
        let Some(row) = row(level) else { return };
        let seconds = if pull.thrown && level <= -2. { pull.seconds * 0.5 } else { pull.seconds };
        self.pulls.push(PullLink {
            pull,
            source,
            deployment: self.actors[source].deployment(),
            target,
            strength: PULL[row],
            distance: hypot(pull.to.0 - e.x, pull.to.1 - e.y),
            turns: self.frame().wait(seconds as f32),
            touched: false,
            stopped: false,
        });
    }

    pub fn front(&self, unit: usize) -> (f64, f64) {
        let a = &self.actors[unit];
        let (dx, dy) = forward(&a.dir);
        (a.x + dx * 0.5, a.y + dy * 0.5)
    }
}
