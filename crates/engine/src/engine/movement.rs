use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnemyRelocation {
    ReachableGround,
    AnyEnemy,
}

impl Actor {
    pub fn direction(&self) -> &str {
        &self.dir
    }

    pub fn last_attack_time(&self) -> f64 {
        self.last_attack_at
    }

    pub fn last_exit_reason(&self) -> Option<DeathReason> {
        self.exit_reason
    }
}

// Most walkers use a steering factor of 8 and a maximum force of 10.
pub(super) fn steering(key: &str) -> (f64, f64) {
    match key {
        "enemy_2050_smsha" => (8., 100.),
        "enemy_1005_yokai"
        | "enemy_1005_yokai_2"
        | "enemy_1005_yokai_3"
        | "enemy_1017_defdrn"
        | "enemy_1040_bombd"
        | "enemy_1041_lazerd"
        | "enemy_1041_lazerd_2"
        | "enemy_1042_frostd"
        | "enemy_1112_emppnt"
        | "enemy_1112_emppnt_2" => (20., 100.),
        _ => (8., 10.),
    }
}
fn clamp_magnitude(x: f64, y: f64, max: f64) -> (f64, f64) {
    // Most steps stay below the limit and need no length.
    if x * x + y * y <= max * max {
        return (x, y);
    }
    let m = hypot(x, y);
    (x * max / m, y * max / m)
}

// The same length decides arrival, movement and the steering direction.
fn predicted_position(
    (x, y): (f64, f64),
    (tx, ty): (f64, f64),
    (ox, oy): (f64, f64),
    travel: f64,
) -> (f64, Option<(f64, f64)>) {
    let distance = hypot(tx - x, ty - y);
    (distance, (distance <= travel).then_some((tx - ox, ty - oy)))
}

#[inline]
pub(super) fn position_tile((x, y): (f64, f64)) -> Tile {
    (crate::math::round_to_i32(y), crate::math::round_to_i32(x))
}

fn return_direction(grid: &Grid, (x, y): (f64, f64)) -> (f64, f64) {
    let (r, c) = position_tile((x, y));
    let [r0, r1, c0, c1] = grid.rect;
    let dx = if c < c0 {
        f64::from(c0) - x
    } else if c > c1 {
        f64::from(c1) - x
    } else {
        0.
    };
    let dy = if r < r0 {
        f64::from(r0) - y
    } else if r > r1 {
        f64::from(r1) - y
    } else {
        0.
    };
    let distance = hypot(dx, dy);
    (dx / distance, dy / distance)
}

fn passable_delta(grid: &Grid, tile: Tile, (x, y): (f64, f64), (dx, dy): (f64, f64)) -> (f64, f64) {
    let next = position_tile((x + dx, y + dy));
    if next == tile || !grid.inside(tile) || grid.walkable(next) {
        return (dx, dy);
    }
    let (nx, ny) = (f64::from(next.1) - x, f64::from(next.0) - y);
    let length = hypot(nx, ny);
    let (nx, ny) = (nx / length, ny / length);
    let dot = dx * nx + dy * ny;
    (dx - 2. * dot * nx, dy - 2. * dot * ny)
}

// Near a wall, the footprint widens the horizontal probe. Push back by
// twice the overshoot, averaging the two axes for a diagonal obstacle.
fn obstacle_avoid_force(grid: &Grid, (r, c): Tile, x: f64, y: f64) -> (f64, f64) {
    const HALF_BODY_WIDTH: f64 = 0.2;
    const EIGHT: [(i32, i32); 8] = [
        (0, 1),
        (1, 1),
        (1, 0),
        (1, -1),
        (0, -1),
        (-1, -1),
        (-1, 0),
        (-1, 1),
    ];
    let valid = Grid::on_stage;
    if !valid((r, c)) {
        return (0., 0.);
    }
    if grid.obstacle_like((r, c)) {
        let mut best = (f64::INFINITY, (0., 0.));
        for (dr, dc) in EIGHT {
            let t = (r + dr, c + dc);
            if valid(t) && !grid.obstacle_like(t) {
                let d2 = (x - t.1 as f64).powi(2) + (y - t.0 as f64).powi(2);
                if d2 < best.0 {
                    best = (d2, (dc as f64, dr as f64));
                }
            }
        }
        let (bx, by) = best.1;
        let m = hypot(bx, by);
        return if m > 0. { (bx / m, by / m) } else { (0., 0.) };
    }
    // Only the obstacles on the sides the footprint leans over push it.
    let (dx, dy) = (x - f64::from(c), y - f64::from(r));
    let (dc, dr) = (if dx > 0. { 1 } else { -1 }, if dy > 0. { 1 } else { -1 });
    let probe_x = f64::from(dc) * HALF_BODY_WIDTH + x;
    let (px, py) = ((probe_x - f64::from(c)).abs() - 0.25, dy.abs() - 0.25);
    let blocked = |dr, dc| valid((r + dr, c + dc)) && grid.obstacle_like((r + dr, c + dc));
    let (mut fx, mut fy) = (0., 0.);
    if px > 0. && blocked(0, dc) {
        fx += px;
    }
    if py > 0. && blocked(dr, 0) {
        fy += py;
    }
    if px > 0. && py > 0. && blocked(dr, dc) {
        let mean = (px + py) * 0.5;
        fx += mean;
        fy += mean;
    }
    (-2. * fx * f64::from(dc), -2. * fy * f64::from(dr))
}

pub(super) struct BlockWalk {
    blocker: usize,
    detached: Option<Rc<[usize]>>,
}

const BLOCK_SEARCH_TURNS: u32 = 3;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct BlockTicker {
    /// Block radius scale on the previous turn.
    radius: f64,
    deployment: u32,
    next: u32,
}

/// The least distance between a blocker and the enemy it holds.
const MIN_BLOCK_DISTANCE: f64 = 0.5;
const BLOCK_SLIDE: f32 = 0.2;

/// A held enemy on its way to where it will stand.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BlockSlide {
    from: (f64, f64),
    to: (f64, f64),
    turns: u32,
}

impl Actor {
    /// Where the held enemy comes to stand.
    fn block_position(&self) -> (f64, f64) {
        self.block_slide.map_or(self.position(), |slide| slide.to)
    }
}

impl Battle {
    pub(super) fn block_turn(&mut self, i: usize) {
        let a = &mut self.actors[i];
        let radius = a.add(Attr::BlockRadiusScale);
        if a.block_ticker.deployment != a.seq {
            a.block_ticker = BlockTicker {
                radius,
                deployment: a.seq,
                next: self.tick,
            };
        }
        // A change in block radius makes a flying blocker release its enemies and search again.
        let reach_changed = a.block_ticker.radius != radius && a.flag(Flag::BlockFly);
        a.block_ticker.radius = radius;
        let search = self.tick >= a.block_ticker.next;
        if search {
            a.block_ticker.next = self.tick + BLOCK_SEARCH_TURNS;
        }
        if !a.held.is_empty() && (a.hidden || a.flag(Flag::NoBlock) || a.flag(Flag::Sleep)) {
            self.release_held(i);
        } else if !a.held.is_empty() {
            if reach_changed {
                self.release_held(i);
            } else {
                self.enforce_capacity(i);
            }
        }
        if search && (self.actors[i].s.block > 0. || !self.actors[i].held.is_empty()) {
            self.search_blockees(i);
        }
    }

    /// One blocker fills its free slots from the enemies in contact, nearest first. An enemy too large for the
    /// slots left is passed over for the next one. Enemies already held, by this unit or another, are not
    /// candidates, so nobody is ever swapped out. Called directly it is an immediate search, which leaves the
    /// counter's phase alone: when a liberator opens its skill, and when a hook or net lets go of its target
    /// ([`Battle::release_hook`]).
    pub fn search_blockees(&mut self, blocker: usize) {
        let mut room = self.block_room(blocker);
        if room <= 0. {
            return;
        }
        // Sort by squared distance in steps of 0.001, then by actor index.
        let mut near = Vec::new();
        let mut consider = |j| {
            if let Some(distance) = self.block_contact(blocker, j) {
                near.push(((distance / 0.001) as u32, j));
            }
        };
        let b = &self.actors[blocker];
        if (!b.flag(Flag::BlockFly) || (1. + b.add(Attr::BlockRadiusScale)).abs() <= 1.)
            && self.buff_seq.pending_index.borrow().is_empty()
            && self.buff_seq.may_skip()
            && let Some(enemies) = self.enemy_grid.around(b.tile())
        {
            enemies.for_each(consider);
        } else {
            self.field_foes().for_each(|(j, _)| consider(j));
        }
        near.sort_unstable();
        // A large enemy can occupy multiple cells and counts once toward block capacity.
        near.dedup();
        near.retain(|&(_, j)| {
            let volume = self.actors[j].enemy.as_ref().unwrap().block_cnt;
            let fits = room > 0. && volume <= room;
            if fits {
                room -= volume;
            }
            fits
        });
        for (_, j) in near {
            // Check again: an earlier contact may have triggered a reaction.
            let volume = self.actors[j].enemy.as_ref().unwrap().block_cnt;
            if volume <= self.block_room(blocker) && self.block_contact(blocker, j).is_some() {
                self.hold_enemy(blocker, j);
            }
        }
    }

    /// Take an enemy, which then glides to where it will stand.
    pub(crate) fn hold_enemy(&mut self, blocker: usize, enemy: usize) {
        let mut to = self.block_stand(blocker, enemy);
        self.on_block_stand(blocker, enemy, &mut to);
        let held = &mut self.actors[enemy];
        held.block_slide = Some(BlockSlide {
            from: held.position(),
            to,
            turns: 0,
        });
        held.fields.presence.set_blocker(Some(blocker));
        self.actors[blocker].held.push(enemy);
        self.on_blocked(blocker, enemy);
    }

    /// Where a newly held enemy comes to stand: at least half a tile from the blocker, and turned around it away
    /// from any enemy already standing there.
    fn block_stand(&self, blocker: usize, enemy: usize) -> (f64, f64) {
        let normalized = |(x, y): (f64, f64)| {
            let length = hypot(x, y);
            if length > 1e-5 {
                (x / length, y / length)
            } else {
                (0., 0.)
            }
        };
        let (cx, cy) = self.actors[blocker].position();
        let e = &self.actors[enemy];
        let mut offset = (e.x - cx, e.y - cy);
        if hypot(offset.0, offset.1) < MIN_BLOCK_DISTANCE {
            let (x, y) = normalized(offset);
            offset = (x * MIN_BLOCK_DISTANCE, y * MIN_BLOCK_DISTANCE);
        }
        let gap = |j: usize| {
            let (x, y) = self.actors[j].block_position();
            (cx + offset.0 - x, cy + offset.1 - y)
        };
        let held = &self.actors[blocker].held;
        if held.iter().all(|&j| {
            let (x, y) = gap(j);
            x * x + y * y >= 0.01
        }) {
            return (cx + offset.0, cy + offset.1);
        }
        let mut turn = (0., 0.);
        for &j in held {
            let away = gap(j);
            let distance = hypot(away.0, away.1);
            if distance < 0.1 {
                let (x, y) = self.actors[j].block_position();
                let (x, y) = normalized((y - cy, cx - x));
                turn = (turn.0 + x, turn.1 + y);
            } else if distance < 0.4 {
                let (x, y) = normalized(away);
                let weight = (0.4 - distance) * 50.;
                turn = (turn.0 + x * weight, turn.1 + y * weight);
            }
        }
        let (x, y) = normalized(turn);
        let radius = hypot(offset.0, offset.1);
        let (x, y) = normalized((x * 0.2 + offset.0, y * 0.2 + offset.1));
        (cx + x * radius, cy + y * radius)
    }

    /// The 0.2 s glide of a held enemy to its stand.
    pub(super) fn slide_to_stand(&mut self, i: usize) {
        let turns = self.frame().wait(BLOCK_SLIDE);
        let enemy = &mut self.actors[i];
        let Some(slide) = &mut enemy.block_slide else {
            return;
        };
        slide.turns += 1;
        let part = f64::from(slide.turns) / f64::from(turns);
        let at = (
            slide.from.0 + (slide.to.0 - slide.from.0) * part,
            slide.from.1 + (slide.to.1 - slide.from.1) * part,
        );
        if slide.turns == turns {
            enemy.block_slide = None;
        }
        enemy.place_at(at);
        enemy.clear_route();
    }

    fn block_room(&self, blocker: usize) -> f64 {
        let b = &self.actors[blocker];
        let used: f64 = b
            .held
            .iter()
            .filter_map(|&j| self.actors[j].enemy.as_ref())
            .map(|e| e.block_cnt)
            .sum();
        b.s.block - used
    }

    /// The squared distance to an enemy this unit could hold now, slots aside.
    fn block_contact(&self, blocker: usize, enemy: usize) -> Option<f64> {
        let e = &self.actors[enemy];
        if e.blocker.is_some()
            || !e.alive
            || e.hidden
            || e.is_unbalanced()
            || e.any_flag(const { flag_mask([Flag::Unblockable, Flag::Levitate, Flag::Fear, Flag::Sleep]) })
        {
            return None;
        }
        let b = &self.actors[blocker];
        let flying = e.is_flying();
        let distance = Self::block_contact_distance(e, b, flying)?;
        self.blocker_for(blocker, flying).then_some(distance)
    }

    // Check the slots and the contact radius separately.
    fn blocker_for(&self, blocker: usize, flying: bool) -> bool {
        let b = &self.actors[blocker];
        if b.is_enemy()
            || !b.alive
            || b.hidden
            || b.any_flag(const { flag_mask([Flag::NoBlock, Flag::Sleep, Flag::NoNewBlock]) })
        {
            return false;
        }
        if flying && !b.flag(Flag::BlockFly) {
            return false;
        }
        if !flying {
            let tile = b.tile();
            if b.flag(Flag::Liftoff) || !self.grid.low(tile) || !self.grid.passable(tile) {
                return false;
            }
        }
        true
    }

    fn block_contact_distance(enemy: &Actor, blocker: &Actor, flying: bool) -> Option<f64> {
        let dx = enemy.x - blocker.x;
        let dy = enemy.y - blocker.y;
        let distance = dx * dx + dy * dy;
        // Squared block radius. The radius multiplier applies only to flying enemies.
        let radius = if blocker.device {
            0.4472 * 0.4472
        } else if flying {
            let scale = 1. + blocker.add(Attr::BlockRadiusScale);
            0.79995137 * scale * scale
        } else {
            0.49999037
        };
        (distance <= radius).then_some(distance)
    }

    pub(super) fn unblock(&mut self, i: usize) {
        if let Some(owner) = self.actors[i].blocker {
            self.actors[owner].held.retain(|j| *j != i);
            self.unblock_from(i);
            self.on_unblocked(owner, i);
        }
    }
    /// Clear the blocked state of an enemy already off its blocker's list; a hiding enemy re-hides later.
    fn unblock_from(&mut self, i: usize) {
        self.actors[i].fields.presence.set_blocker(None);
        self.actors[i].block_slide = None;
        self.actors[i].suppress_stealth_on_release();
    }
    /// Change an enemy's exact coordinates without changing its route leg or blocker.
    /// The caller selects the position; the route is replanned on the next movement turn.
    pub fn reposition_enemy(&mut self, unit: usize, (x, y): (f64, f64)) {
        self.drop_pulls(unit);
        let actor = &mut self.actors[unit];
        let root = actor.grid_root();
        actor.set_position((x, y));
        actor.clear_route();
        // Allied effects can relocate an enemy after the frame's search index was built.
        // The query checks live positions, so the old bucket can be cleared on the next frame.
        if actor.alive && actor.is_enemy() && actor.grid_root() != root {
            self.index_enemy_grid(unit);
        }
    }

    /// Relocate an enemy and replan from the new position on its current route leg.
    pub fn relocate_enemy(
        &mut self,
        enemy: usize,
        (row, col): Tile,
        mode: EnemyRelocation,
    ) -> bool {
        let Some(actor) = self.actors.get(enemy) else {
            return false;
        };
        if !actor.is_enemy() || !actor.is_alive() {
            return false;
        }
        if mode == EnemyRelocation::ReachableGround
            && (actor.is_flying()
                || actor.flag(Flag::SelfBound)
                || !self.grid.ground_passable((row, col))
                || !self.grid.ground_reachable(actor.tile(), (row, col)))
        {
            return false;
        }
        self.reposition_enemy(enemy, (f64::from(col), f64::from(row)));
        self.unblock(enemy);
        true
    }

    /// The first and last row and column an enemy keeps to. A route in the air may pass outside the players' field, up
    /// to the edge of the map: the helm of a pair sends its drones along the row below. A walker's route never leaves the field, so walkers are kept to it.
    pub(super) fn enemy_bounds(&self, flies: bool) -> [f64; 4] {
        if flies {
            [0., f64::from(targeting::ROWS - 1), 0., f64::from(targeting::COLS - 1)]
        } else {
            self.grid.rect.map(f64::from)
        }
    }

    // Keep the position inside the outermost tile.
    pub(super) fn clamp_enemy_position(&mut self, enemy: usize) {
        if self.actors[enemy].fixed_device {
            return;
        }
        let margin = 0.5 - 1. / 1048576.;
        let [r0, r1, c0, c1] = self.enemy_bounds(self.actors[enemy].flies_route());
        let actor = &mut self.actors[enemy];
        actor.place(actor.x.clamp(c0 - margin, c1 + margin), actor.y.clamp(r0 - margin, r1 + margin));
    }

    /// Hide an enemy on boarding and pin its position on each carrier tick.
    pub fn carry_enemy(&mut self, carrier: usize, passenger: usize) -> bool {
        let Some(actor) = self.actors.get(passenger) else {
            return false;
        };
        let Some(bus) = self.actors.get(carrier) else {
            return false;
        };
        if carrier == passenger
            || !bus.is_enemy()
            || !bus.alive
            || !actor.is_enemy()
            || !actor.alive
        {
            return false;
        }
        let position = bus.position();
        match actor.enemy_carrier {
            Some(owner) if owner == carrier => {}
            None if !actor.hidden => {
                let actor = &mut self.actors[passenger];
                actor.enemy_carrier = Some(carrier);
                actor.fields.presence.set_hidden(true);
                actor.swinging = false;
                self.unblock(passenger);
            }
            _ => return false,
        }
        let actor = &mut self.actors[passenger];
        actor.place_at(position);
        actor.moving = false;
        true
    }

    /// Unhide a carried enemy. Replace its route with just the specified owner's remaining legs.
    pub fn unload_enemy(&mut self, passenger: usize, position: (f64, f64), route_owner: usize) {
        let Some(actor) = self.actors.get(passenger) else {
            return;
        };
        if actor.enemy_carrier.is_none() {
            return;
        }
        let Some(route) = self.actors.get(route_owner).map(|actor| &actor.route) else {
            return;
        };
        let (start, has_checkpoints) = (route.start, route.has_checkpoints);
        let skip_wait = matches!(route.legs.get(route.leg), Some(Leg::Wait(_)));
        let legs = route
            .legs
            .get(route.leg + usize::from(skip_wait)..)
            .unwrap_or_default()
            .to_vec();
        let actor = &mut self.actors[passenger];
        actor.enemy_carrier = None;
        if !actor.alive {
            return;
        }
        actor.place_at(position);
        actor.fields.presence.set_hidden(false);
        actor.swinging = false;
        actor.stand = f64::NEG_INFINITY;
        self.clamp_enemy_position(passenger);
        let actor = &mut self.actors[passenger];
        actor.route = Route {
            start,
            has_checkpoints,
            stable_node: actor.route.stable_node,
            legs,
            ..Default::default()
        };
    }

    /// Unhide a carried enemy at a point and send it along a new route that ends at `end` (the route a map
    /// device gives its released passengers).
    pub fn unload_enemy_to(&mut self, passenger: usize, position: (f64, f64), end: Tile) {
        let Some(actor) = self.actors.get(passenger) else {
            return;
        };
        if actor.enemy_carrier.is_none() {
            return;
        }
        let actor = &mut self.actors[passenger];
        actor.enemy_carrier = None;
        if !actor.alive {
            return;
        }
        actor.place_at(position);
        actor.fields.presence.set_hidden(false);
        actor.swinging = false;
        actor.stand = f64::NEG_INFINITY;
        self.clamp_enemy_position(passenger);
        let [r0, r1, c0, c1] = self.grid.rect;
        let end = (end.0.clamp(r0, r1), end.1.clamp(c0, c1));
        let actor = &mut self.actors[passenger];
        actor.route = Route {
            start: actor.tile(),
            stable_node: actor.route.stable_node,
            legs: vec![Leg::Move(MoveCheckpoint::centered(end), true)],
            ..Default::default()
        };
    }

    /// Whether this enemy is an enemy-side map device (it neither walks nor holds the battle open).
    pub fn is_fixed_device_enemy(&self, i: usize) -> bool {
        self.actors[i].fixed_device
    }

    /// Visit the enemies this unit blocks. Releasing one enemy during the walk shifts the live list,
    /// while a full release leaves the walk on the old list.
    pub fn for_each_blocked(&mut self, blocker: usize, mut visit: impl FnMut(&mut Self, usize)) {
        let walk = self.block_walks.len();
        self.block_walks.push(BlockWalk {
            blocker,
            detached: None,
        });
        for position in 0.. {
            let held = self.block_walks[walk]
                .detached
                .as_deref()
                .unwrap_or(&self.actors[blocker].held);
            let Some(&target) = held.get(position) else {
                break;
            };
            visit(self, target);
        }
        self.block_walks.pop();
    }

    /// Let go of everything this unit holds, oldest first.
    pub fn release_held(&mut self, i: usize) {
        let held = std::mem::take(&mut self.actors[i].held);
        if held.is_empty() {
            return;
        }
        let mut detached = None;
        for walk in &mut self.block_walks {
            if walk.blocker == i && walk.detached.is_none() {
                walk.detached = Some(Rc::clone(
                    detached.get_or_insert_with(|| Rc::from(held.as_slice())),
                ));
            }
        }
        // Everything is let go before anyone hears of it.
        for &j in &held {
            if self.actors[j].blocker == Some(i) {
                self.unblock_from(j);
            }
        }
        for j in held {
            self.on_unblocked(i, j);
        }
    }
    pub fn release(&mut self, i: usize) {
        self.unblock(i);
        self.release_held(i);
    }
    pub fn set_enemy_block_weight(&mut self, enemy: usize, weight: f64) {
        let actor = &mut self.actors[enemy];
        if let Some(definition) = &mut actor.enemy {
            Rc::make_mut(definition).block_cnt = weight;
        }
        if let Some(blocker) = actor.blocker {
            self.enforce_capacity(blocker);
        }
    }
    /// Release the most recently blocked enemies first until the rest fit.
    pub(super) fn enforce_capacity(&mut self, i: usize) {
        let mut used: f64 = self.actors[i]
            .held
            .iter()
            .map(|&j| self.actors[j].enemy.as_ref().unwrap().block_cnt)
            .sum();
        while used > self.actors[i].s.block {
            let Some(j) = self.actors[i].held.last().copied() else {
                break;
            };
            used -= self.actors[j].enemy.as_ref().unwrap().block_cnt;
            self.unblock(j);
        }
    }
    pub(super) fn leak(&mut self, i: usize, timeout: bool) {
        let a = &self.actors[i];
        let s = a.spawn_input();
        let owner = a
            .field_owner
            .and_then(|slot| self.field.players.get(slot))
            .map_or(self.owner.as_str(), |player| player.id.as_str());
        let lpr = a.enemy.as_ref().unwrap().lpr;
        let mut entry = json!({"enemyKey":a.key,"mods":s["mods"],"lpr":lpr,"sourcePlayerId":s.get("sourcePlayerId").and_then(Value::as_str).unwrap_or(owner),"tag":s["tag"],"counted":a.counted || a.is_boss(),"spawned":true});
        if a.is_boss() {
            entry["boss"] = json!(true);
        }
        if a.unite_runtime {
            entry["uniteRuntime"] = json!(true);
        }
        if s["isToken"] == true {
            entry["isToken"] = json!(true);
        }
        self.leaks.push(entry);
        if a.in_total {
            self.leaked_in_total += 1;
        }
        if a.counted {
            self.leaked += 1;
        }
        if !timeout {
            if self.field.players.len() > 1 {
                self.record_field_leak(i, false);
            }
            self.exit_field(i);
            if let Some(events) = &mut self.match_events {
                events.push(json!(["enemyLeak", lpr]));
            }
        }
    }
    /// Take an enemy that reached an exit off the field.
    pub(super) fn exit_field(&mut self, i: usize) {
        self.actors[i].fields.presence.set_alive(false);
        self.actors[i].enemy_list_exit = Some(self.tick);
        self.release(i);
        self.notify_enemy_departure(i, DeathReason::Leak);
        self.dispatch_death(i, DeathReason::Leak, None, false);
    }
    /// Refresh the safe next node from the tile under the enemy. The route's endpoint
    /// is a separate target so its offset and reach radius never affect flow nodes.
    fn ground_heading(
        &mut self,
        i: usize,
        checkpoint: MoveCheckpoint,
        tile: Tile,
    ) -> Option<(f64, f64)> {
        let a = &mut self.actors[i];
        let position = (a.x + a.route.cursor_offset.0, a.y + a.route.cursor_offset.1);
        // Rebirth, fear and forced movement can clear the route while the
        // enemy is still in the same tile and the grid has not changed.
        if a.route.path.is_empty()
            || a.route.planned != Some(tile)
            || self.grid.version != a.route.version
        {
            a.route.path = self.grid.ground_flow_path(tile, checkpoint.tile);
            a.route.point = 0;
            a.route.planned = Some(tile);
            a.route.version = self.grid.version;
        }
        if tile == checkpoint.tile {
            return self.grid.walkable(tile).then_some(checkpoint.target);
        }
        // Only a route without checkpoints visits every node stably: the selected node is remembered separately
        // from the current tile's flow path, which is used to estimate the distance to the exit.
        if !a.route.has_checkpoints {
            if a.route.stable_node == Some(tile) && self.grid.walkable(tile) {
                let centre = (f64::from(tile.1), f64::from(tile.0));
                if hypot(position.0 - centre.0, position.1 - centre.1) > 0.25 {
                    return Some(centre);
                }
            }
            a.route.stable_node = a.route.path.first().copied();
        }
        let &next = a.route.path.first()?;
        Some((f64::from(next.1), f64::from(next.0)))
    }

    /// Flyers steer directly toward the checkpoint over ground obstacles.
    fn move_by_cursor(&mut self, i: usize, checkpoint: MoveCheckpoint, budget: &mut f64) -> bool {
        let speed = self.actors[i].s.speed * 0.5;
        if speed <= 0. {
            self.actors[i].moving = false;
            return false;
        }
        let a = &self.actors[i];
        let (x, y) = a.position();
        let (ox, oy) = a.route.cursor_offset;
        let position = (x + ox, y + oy);
        let tile = position_tile(position);
        let flying = a.flies_route();
        let heading = if flying { Some(checkpoint.target) } else { self.ground_heading(i, checkpoint, tile) };
        let a = &mut self.actors[i];
        let direction = if !flying && !self.grid.inside(tile) {
            return_direction(&self.grid, position)
        } else if let Some(target) = heading {
            let (distance, arrival) =
                predicted_position(position, target, (ox, oy), speed * *budget);
            if let Some((x, y)) = arrival {
                a.place(x, y);
                a.moving = distance > 0.;
                *budget = 0.;
                return true;
            }
            (
                (target.0 - position.0) / distance,
                (target.1 - position.1) / distance,
            )
        } else {
            a.moving = false;
            return false;
        };
        let velocity = self.steering_velocity(i, tile, direction, speed, *budget);
        let delta = (velocity.0 * *budget, velocity.1 * *budget);
        let (dx, dy) = if flying { delta } else { passable_delta(&self.grid, tile, position, delta) };
        let a = &mut self.actors[i];
        a.place(a.x + dx, a.y + dy);
        a.moving = dx != 0. || dy != 0.;
        *budget = 0.;
        true
    }

    /// Directs the enemy to the target tile or its nearest reachable neighbour in the four cardinal directions.
    /// `offset` shifts each tile along the way. Returns the chosen tile, or `None` if the enemy must resume its route.
    pub fn trace_ground_tile(&mut self, i: usize, (row, col): Tile, offset: (f64, f64)) -> Option<Tile> {
        let start = self.actors[i].tile();
        let steps = |tile: Tile| self.grid.flow_node(start, tile, false).map(|(cost, _)| cost);
        let tile = if steps((row, col)).is_some() {
            Some((row, col))
        } else {
            [(row + 1, col), (row, col + 1), (row - 1, col), (row, col - 1)]
                .into_iter()
                .filter_map(|tile| Some((steps(tile)?, tile)))
                .min_by_key(|&(cost, _)| cost)
                .map(|(_, tile)| tile)
        };
        let route = &mut self.actors[i].route;
        route.trace = tile.map(|tile| MoveCheckpoint::new(tile, offset, 0.));
        route.path.clear();
        tile
    }

    pub fn stop_trace(&mut self, i: usize) {
        self.actors[i].route.trace = None;
    }

    // Straight at the flow map's safe next tile, that tile and the last
    // one both shifted by the reached offset.
    fn move_traced(&mut self, i: usize, trace: MoveCheckpoint) {
        let dt = self.dt();
        let a = &self.actors[i];
        let speed = a.s.speed * 0.5;
        let position = a.position();
        let tile = position_tile(position);
        let direction = if !self.grid.inside(tile) {
            return_direction(&self.grid, position)
        } else {
            let next = self.grid.flow_node(tile, trace.tile, false).and_then(|(_, next)| next).unwrap_or(trace.tile);
            let dx = trace.target.0 + f64::from(next.1 - trace.tile.1) - position.0;
            let dy = trace.target.1 + f64::from(next.0 - trace.tile.0) - position.1;
            let distance = hypot(dx, dy);
            if distance > 1e-5 { (dx / distance, dy / distance) } else { (0., 0.) }
        };
        let velocity = self.steering_velocity(i, tile, direction, speed, dt);
        let (dx, dy) = passable_delta(&self.grid, tile, position, (velocity.0 * dt, velocity.1 * dt));
        let a = &mut self.actors[i];
        a.place(a.x + dx, a.y + dy);
        a.moving = dx != 0. || dy != 0.;
    }

    fn steering_velocity(
        &mut self,
        i: usize,
        tile: Tile,
        (ux, uy): (f64, f64),
        speed: f64,
        dt: f64,
    ) -> (f64, f64) {
        let a = &mut self.actors[i];
        let ((ax, ay), (factor, max_force)) = if self.steering_enabled && a.flies_route() {
            ((0., 0.), a.steering)
        } else if self.steering_enabled {
            a.route.avoid_frames += 1;
            if a.route.avoid_frames == 3 {
                a.route.avoid_frames = 0;
                let (ox, oy) = a.route.cursor_offset;
                let (px, py) = obstacle_avoid_force(&self.grid, tile, a.x + ox, a.y + oy);
                let along = px * ux + py * uy;
                a.route.avoid = (px - along * ux, py - along * uy);
            }
            (a.route.avoid, a.steering)
        } else {
            ((0., 0.), (100., 100.))
        };
        let (vx, vy) = a.route.velocity;
        let scale = if ax == 0. && ay == 0. {
            1.
        } else {
            (hypot(vx, vy) / speed).max(0.5)
        };
        let (fx, fy) = clamp_magnitude(
            (ux * speed - vx) * factor + ax * scale,
            (uy * speed - vy) * factor + ay * scale,
            max_force,
        );
        a.route.velocity = clamp_magnitude(vx + fx * dt, vy + fy * dt, speed);
        a.route.velocity
    }

    fn reached_gate(&self, i: usize, gate: MoveCheckpoint) -> bool {
        let a = &self.actors[i];
        let (ox, oy) = a.route.cursor_offset;
        let position = (
            a.x + ox + f64::from(gate.tile.1) - gate.target.0,
            a.y + oy + f64::from(gate.tile.0) - gate.target.1,
        );
        let dx = position.0 - f64::from(gate.tile.1);
        let dy = position.1 - f64::from(gate.tile.0);
        // The 0.05 gate is strictly inside its tile. Avoid terrain and distance
        // checks until the cursor is inside that tile, preserving the exact edge.
        dx.abs() < 0.5
            && dy.abs() < 0.5
            && (a.flies_route() || self.grid.walkable(gate.tile))
            && hypot(dx, dy) <= 0.05 + 1e-9
    }

    fn checkpoint_reached(&mut self, i: usize, point: MoveCheckpoint) -> bool {
        let a = &self.actors[i];
        let (ox, oy) = a.route.cursor_offset;
        let pos = (a.x + ox, a.y + oy);
        point.reached(pos.0, pos.1)
            || (!point.always_check
                && !a.flies_route()
                && self.ground_heading(i, point, position_tile(pos)).is_none())
    }

    /// Final-stage leaders follow waits and patrols even on their route's exit tile.
    fn can_exit(&self, i: usize) -> bool {
        self.final_phase.is_none() || !self.actors[i].is_boss()
    }

    /// The end of the enemy's route, if it leaves the field there.
    fn exit_gate(&self, i: usize) -> Option<MoveCheckpoint> {
        match self.actors[i].route.legs.last() {
            Some(&Leg::Move(point, true)) if self.ground_flow && self.can_exit(i) => Some(point),
            _ => None,
        }
    }

    /// Fear and attraction pause checkpoint progress. Wait timers and the exit check remain active.
    pub(super) fn tick_astray(&mut self, i: usize) {
        let dt = self.dt();
        let a = &mut self.actors[i];
        if !a.alive {
            return;
        }
        let route = &mut a.route;
        let leg = route.legs.get(route.leg).cloned();
        if let Some(Leg::Wait(t)) = leg {
            let left = route.wait.get_or_insert(t);
            *left = (*left - dt).max(0.);
        }
        let last = matches!(leg, Some(Leg::Move(_, true)) | None);
        if (last || !route.visit_every_checkpoint)
            && let Some(gate) = self.exit_gate(i)
            && self.reached_gate(i, gate)
        {
            self.reach_exit(i);
        }
    }

    pub(super) fn advance(&mut self, i: usize, mut standing: bool) {
        if self.actors[i].fixed_device {
            self.actors[i].moving = false;
            return;
        }
        if !self.actors[i].hidden && self.actors[i].flag(Flag::Attract) {
            if standing {
                self.actors[i].moving = false;
            } else {
                self.move_attracted(i);
            }
            self.tick_astray(i);
            return;
        }
        if !self.actors[i].hidden && let Some(trace) = self.actors[i].route.trace {
            if standing {
                self.actors[i].moving = false;
            } else {
                self.move_traced(i, trace);
            }
            return;
        }
        let can_exit = self.can_exit(i);
        let mut budget = self.dt();
        for _ in 0..16 {
            let a = &self.actors[i];
            let Some(leg) = a.route.legs.get(a.route.leg).cloned() else {
                if can_exit {
                    self.reach_exit(i);
                }
                return;
            };
            // Portals move the enemy immediately. The next checkpoint advances on the next frame.
            if budget <= 1e-9 && !matches!(leg, Leg::Hide | Leg::Appear(_)) {
                return;
            }
            let flying = a.flies_route();
            let cursor = self.ground_flow;
            if !a.route.visit_every_checkpoint
                && !matches!(leg, Leg::Move(_, true))
                && let Some(gate) = self.exit_gate(i)
                && self.reached_gate(i, gate)
            {
                self.reach_exit(i);
                return;
            }
            match leg {
                Leg::Move(checkpoint, last) => {
                    if standing {
                        self.actors[i].moving = false;
                        if !cursor {
                            return;
                        }
                        budget = 0.;
                    }
                    if cursor {
                        let reached = if last {
                            self.reached_gate(i, checkpoint)
                        } else {
                            self.checkpoint_reached(i, checkpoint)
                        };
                        if !reached {
                            if standing || !self.move_by_cursor(i, checkpoint, &mut budget) {
                                return;
                            }
                            let reached = if last {
                                self.reached_gate(i, checkpoint)
                            } else {
                                self.checkpoint_reached(i, checkpoint)
                            };
                            if !reached {
                                return;
                            }
                        }
                    } else {
                        let end = checkpoint.tile;
                        let version = self.grid.version;
                        let a = &self.actors[i];
                        if a.route.path.is_empty() || a.route.version != version {
                            let tile = a.tile();
                            let mut path = if flying {
                                vec![end]
                            } else {
                                self.grid.field_path(tile, end)
                            };
                            if path.is_empty() {
                                path.push(end);
                            } else if !flying
                                && (a.x != tile.1 as f64 || a.y != tile.0 as f64)
                                && !self.grid.straight(a.x, a.y, path[0])
                            {
                                path.insert(0, a.tile());
                            }
                            let r = &mut self.actors[i].route;
                            r.path = path;
                            r.point = 0;
                            r.version = version;
                        }
                        let speed = self.actors[i].s.speed * 0.5;
                        self.actors[i].moving = speed > 0.;
                        if speed <= 0. {
                            return;
                        }
                        let mut dist = speed * budget;
                        for _ in 0..64 {
                            if dist <= 1e-9 {
                                break;
                            }
                            let a = &mut self.actors[i];
                            let Some(&(pr, pc)) = a.route.path.get(a.route.point) else {
                                break;
                            };
                            let target = if (pr, pc) == end {
                                checkpoint.target
                            } else {
                                (f64::from(pc), f64::from(pr))
                            };
                            let (ox, oy) = a.route.cursor_offset;
                            let dx = target.0 - ox - a.x;
                            let dy = target.1 - oy - a.y;
                            let d = hypot(dx, dy);
                            if d <= dist {
                                a.place(target.0 - ox, target.1 - oy);
                                dist -= d;
                                a.route.point += 1;
                            } else {
                                a.place(a.x + (dx / d) * dist, a.y + (dy / d) * dist);
                                dist = 0.;
                            }
                        }
                        budget = dist / speed;
                        let r = &mut self.actors[i].route;
                        if r.point < r.path.len() {
                            return;
                        }
                    }
                    if last {
                        if !can_exit {
                            self.actors[i].moving = false;
                        } else {
                            self.reach_exit(i);
                        }
                        return;
                    }
                }
                Leg::Wait(t) => {
                    self.actors[i].moving = false;
                    let r = &mut self.actors[i].route;
                    let left = r.wait.get_or_insert(t);
                    let used = budget.min(*left);
                    *left -= used;
                    budget -= used;
                    if *left > 1e-9 {
                        return;
                    }
                    r.wait = None;
                    if cursor && used > 0. {
                        budget = 0.;
                    }
                }
                Leg::Hide => {
                    // Leaving the field ends the attack stand and any block.
                    if !self.actors[i].hidden {
                        self.actors[i].fields.presence.set_hidden(true);
                        self.unblock(i);
                    }
                    self.actors[i].stand = f64::NEG_INFINITY;
                    standing = false;
                    if cursor {
                        if budget <= 1e-9 {
                            return;
                        }
                        budget = 0.;
                    }
                }
                Leg::Appear(p) => {
                    let a = &mut self.actors[i];
                    a.fields.presence.set_hidden(false);
                    a.place(p.1 as f64, p.0 as f64);
                }
            }
            let r = &mut self.actors[i].route;
            r.leg += 1;
            r.path.clear();
            r.planned = None;
        }
    }
    fn flow_remaining(&self, a: &Actor) -> Option<f64> {
        let route = &a.route;
        let (leg, legs, version) = (route.leg, route.legs.len(), self.grid.version);
        let flying = a.flies_route();
        if let Some(known) = route.to_exit.get()
            && self.buff_seq.may_skip()
            && (known.from, known.leg, known.legs, known.version, known.flying) == ((a.x, a.y), leg, legs, version, flying)
        {
            return Some(known.distance);
        }
        let distance = self.flow_distance(a)?;
        route.to_exit.set(Some(ToExit { from: (a.x, a.y), leg, legs, version, flying, distance }));
        Some(distance)
    }

    fn flow_distance(&self, a: &Actor) -> Option<f64> {
        let route = &a.route;
        // The remaining distance skips waits and uses the flow field of the next move leg.
        // Later checkpoints contribute integer costs between tiles.
        let (x, y) = (a.x + route.cursor_offset.0, a.y + route.cursor_offset.1);
        let mut tile = position_tile((x, y));
        let mut distance = 0.;
        let mut first = true;
        for leg in route.legs.iter().skip(route.leg) {
            if let Leg::Appear(exit) = leg {
                tile = *exit;
                first = false;
            }
            let Leg::Move(point, _) = leg else { continue };
            if let Some((cost, next)) = self.grid.flow_node(tile, point.tile, a.flies_route()) {
                distance += f64::from(cost);
                if first && let Some(next) = next {
                    let dx = f64::from(next.1 - tile.1);
                    let dy = f64::from(next.0 - tile.0);
                    distance += ((f64::from(tile.1) - x) * dx + (f64::from(tile.0) - y) * dy)
                        / hypot(dx, dy);
                }
            } else if first {
                return Some(hypot(
                    f64::from(point.tile.1) - x,
                    f64::from(point.tile.0) - y,
                ));
            } else {
                return None;
            }
            first = false;
            tile = point.tile;
        }
        Some(distance)
    }

    pub fn remaining(&self, i: usize) -> f64 {
        let a = &self.actors[i];
        let route = &a.route;
        if self.ground_flow
            && route.stationary_end.is_none()
            && let Some(distance) = self.flow_remaining(a)
        {
            return distance;
        }
        let mut tails = vec![];
        let mut start = route.start;
        for (n, l) in route.legs.iter().enumerate() {
            match *l {
                Leg::Move(checkpoint, _) => {
                    let end = checkpoint.tile;
                    if n > route.leg {
                        let mut path = if a.enemy.as_ref().unwrap().flying {
                            Vec::new()
                        } else {
                            self.grid.field_path(start, end)
                        };
                        let length = if path.is_empty() {
                            let (row, col) = route
                                .stationary_end
                                .filter(|_| n + 1 == route.legs.len())
                                .unwrap_or((f64::from(end.0), f64::from(end.1)));
                            hypot(col - f64::from(start.1), row - f64::from(start.0))
                        } else {
                            path.insert(0, start);
                            path.windows(2).rev().fold(0., |v, w| {
                                v + hypot((w[1].1 - w[0].1) as f64, (w[1].0 - w[0].0) as f64)
                            })
                        };
                        tails.push(length);
                    }
                    start = end;
                }
                Leg::Appear(p) => start = p,
                _ => {}
            }
        }
        let mut d = tails.into_iter().rev().fold(0., |v, l| v + l);
        if let Some(Leg::Move(checkpoint, _)) = route.legs.get(route.leg) {
            let end = checkpoint.tile;
            if let Some(&p) = route.path.get(route.point) {
                let s = route.path[route.point..].windows(2).rev().fold(0., |v, w| {
                    v + hypot((w[1].1 - w[0].1) as f64, (w[1].0 - w[0].0) as f64)
                });
                d += hypot(p.1 as f64 - a.x, p.0 as f64 - a.y) + s;
            } else {
                d += hypot(end.1 as f64 - a.x, end.0 as f64 - a.y);
            }
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_that_only_waits_keeps_the_very_point_it_was_put_on() {
        let grid = Grid::new(
            &json!({"r0": 0, "r1": 5, "c0": 0, "c1": 20}),
            &json!(vec![7; crate::engine::stage::ROWS as usize * crate::engine::stage::COLS as usize]),
        )
        .unwrap();
        let end = |start: Value, end: Value| {
            let route = json!({"start": start, "end": end, "checkpoints": [["WAIT", 99999]]});
            compile_spawn_route(&grid, &RouteRow::from_value(&route).unwrap(), (3, 11))
                .map(|route| route.stationary_end)
        };
        assert_eq!(end(json!([3., 11.]), json!([3., 11.])), Ok(Some((3., 11.))));
        assert_eq!(end(json!([3.5, 11.]), json!([3.5, 11.])), Ok(Some((3.5, 11.))));
        assert_eq!(end(json!([3, 11]), json!([1, 2])), Ok(None));
        assert!(end(json!([3, 11]), json!([1.5, 2])).is_err());
    }

    #[test]
    fn checkpoint_uses_a_circle_including_its_edge_and_honours_the_offset() {
        let point = MoveCheckpoint::new((4, 2), (0.25, -0.5), 0.5);
        assert!(point.reached(2.75, 3.5));
        assert!(!point.reached(2.75_f64.next_up(), 3.5));
        assert!(!point.reached(2.65, 3.9));
    }

    #[test]
    fn predict_reached_snaps_a_stationary_cursor_and_includes_equality() {
        assert_eq!(
            predicted_position((0., 0.), (0.08, 0.), (0., 0.), 3. * Frame::FIELD.seconds),
            (0.08, Some((0.08, 0.)))
        );
        assert_eq!(
            predicted_position((0.125, 0.), (0.25, 0.), (0.125, 0.), 0.125),
            (0.125, Some((0.125, 0.)))
        );
        assert_eq!(
            predicted_position((0., 0.), (0.101, 0.), (0., 0.), 3. * Frame::FIELD.seconds),
            (0.101, None)
        );
    }

    #[test]
    fn crossing_wall_reflects_displacement_and_invalid_position_heads_back() {
        let mut grid = Grid::new(
            &json!({"r0":0,"r1":2,"c0":0,"c1":2}),
            &json!(vec![3; 19 * 21]),
        )
        .unwrap();
        let origin = (0.4, 0.);
        let delta = (0.2, 0.1);
        let tile = position_tile(origin);
        assert_eq!(passable_delta(&grid, tile, origin, delta), delta);
        grid.set_platform((0, 1));
        assert_eq!(passable_delta(&grid, tile, origin, delta), (-0.2, 0.1));
        assert_eq!(return_direction(&grid, (-0.6, 1.25)), (1., 0.));
        let (x, y) = return_direction(&grid, (-0.75, -1.));
        assert!((x - 0.6).abs() < 1e-12 && (y - 0.8).abs() < 1e-12);
    }
}
