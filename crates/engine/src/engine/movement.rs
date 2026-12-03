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

pub(super) struct BlockWalk {
    blocker: usize,
    detached: Option<Rc<[usize]>>,
}

impl Battle {
    pub(super) fn check_block(&mut self, i: usize) -> bool {
        let a = &self.actors[i];
        if a.blocker.is_some() {
            return true;
        }
        if a.hidden
            || [Flag::Unblockable, Flag::Levitate, Flag::Fear, Flag::Sleep]
                .into_iter()
                .any(|flag| a.flag(flag))
        {
            return false;
        }
        let flying = a.is_flying();
        let (r, c) = a.tile();
        let mut best = None;
        for (j, b) in self.allies() {
            if !b.alive || b.hidden {
                continue;
            }
            let mobile = b.mobile_summon();
            // Positions more than two apart on an axis round to tiles more than one apart: the tile test below
            // would skip this ally, so skip it before rounding (most pairs on a field end here).
            if !mobile && ((a.x - b.x).abs() > 2. || (a.y - b.y).abs() > 2.) {
                continue;
            }
            let p = b.tile();
            if !mobile
                && ((r - p.0).abs() > 1 || (c - p.1).abs() > 1 || !flying && r != p.0 && c != p.1)
                || !self.blocker_for(j, i, flying)
            {
                continue;
            }
            let dist = Self::block_contact_distance(a, b, flying);
            if dist.is_infinite() {
                continue;
            }
            // JS scans ordinary tiles in row/column order, then mobile allies in
            // entity order. The first candidate wins an exact distance tie.
            let scan = if mobile { (1, (0, 0), j) } else { (0, p, j) };
            if best.is_none_or(|(bd, bp)| (dist, scan) < (bd, bp)) {
                best = Some((dist, scan));
            }
        }
        if let Some((_, (_, _, j))) = best {
            self.actors[i].fields.blocker = Some(j);
            self.actors[j].held.push(i);
            self.on_blocked(j, i);
            true
        } else {
            false
        }
    }
    /// Refresh nearby live contacts before a just-redeployed blocker takes its first turn.
    pub fn refresh_block_contacts(&mut self, blocker: usize) {
        let (row, col) = self.actors[blocker].tile();
        for i in 0..self.actors.len() {
            let enemy = &self.actors[i];
            let (r, c) = enemy.tile();
            if enemy.is_enemy()
                && enemy.alive
                && !enemy.hidden
                && enemy.blocker.is_none()
                && (r - row).abs() <= 1
                && (c - col).abs() <= 1
            {
                self.check_block(i);
            }
        }
    }

    pub(super) fn blocker_for(&self, blocker: usize, enemy: usize, flying: bool) -> bool {
        let b = &self.actors[blocker];
        let Some(e) = &self.actors[enemy].enemy else {
            return false;
        };
        if b.is_enemy()
            || !b.alive
            || b.hidden
            || [Flag::NoBlock, Flag::Sleep, Flag::NoNewBlock]
                .into_iter()
                .any(|flag| b.flag(flag))
        {
            return false;
        }
        if flying && !b.flag(Flag::BlockFly)
            || !flying
                && (b.flag(Flag::Liftoff)
                    || !self.grid.low(b.tile())
                    || !self.grid.passable(b.tile()))
        {
            return false;
        }
        let used: f64 = b
            .held
            .iter()
            .filter_map(|&j| self.actors[j].enemy.as_ref())
            .map(|e| e.block_cnt)
            .sum();
        b.s.block > 0. && used + e.block_cnt <= b.s.block
    }

    pub(super) fn block_contact_distance(enemy: &Actor, blocker: &Actor, flying: bool) -> f64 {
        let dx = enemy.x - blocker.x;
        let dy = enemy.y - blocker.y;
        let distance = dx * dx + dy * dy;
        let radius = if blocker.device {
            0.4472 * 0.4472
        } else if flying {
            let scale = 1. + blocker.add(Attr::BlockRadiusScale);
            0.79995137 * scale * scale
        } else {
            0.49999037
        };
        if distance < radius {
            distance
        } else {
            f64::INFINITY
        }
    }

    pub(super) fn unblock(&mut self, i: usize) {
        if let Some(owner) = self.actors[i].blocker {
            self.actors[owner].held.retain(|j| *j != i);
            self.unblock_from(i);
        }
    }
    /// Clear the blocked state of an enemy already off its blocker's list; a hiding enemy re-hides later.
    fn unblock_from(&mut self, i: usize) {
        self.actors[i].fields.blocker = None;
        self.actors[i].suppress_stealth_on_release();
    }
    /// Change an enemy's exact coordinates without changing its route leg or blocker.
    /// The caller selects the position; the route is replanned on the next movement turn.
    pub fn reposition_enemy(&mut self, unit: usize, (x, y): (f64, f64)) {
        let actor = &mut self.actors[unit];
        actor.fields.x = x;
        actor.fields.y = y;
        actor.clear_route();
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

    pub(super) fn clamp_enemy_position(&mut self, enemy: usize) {
        if self.actors[enemy].fixed_device {
            return;
        }
        let margin = 0.5 - 1. / 1048576.;
        let [r0, r1, c0, c1] = self.grid.rect.map(f64::from);
        let actor = &mut self.actors[enemy];
        actor.fields.x = actor.x.clamp(c0 - margin, c1 + margin);
        actor.fields.y = actor.y.clamp(r0 - margin, r1 + margin);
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
                actor.fields.hidden = true;
                actor.swinging = false;
                self.unblock(passenger);
            }
            _ => return false,
        }
        let actor = &mut self.actors[passenger];
        (actor.fields.x, actor.fields.y) = position;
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
        (actor.fields.x, actor.fields.y) = position;
        actor.fields.hidden = false;
        actor.swinging = false;
        actor.stand = f64::NEG_INFINITY;
        self.clamp_enemy_position(passenger);
        let actor = &mut self.actors[passenger];
        actor.route = Route {
            start: actor.tile(),
            legs,
            ..Default::default()
        };
    }

    /// Unhide a carried enemy at a point and send it along a new route that ends at `end` (the route a map device
    /// gives its released passengers).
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
        (actor.fields.x, actor.fields.y) = position;
        actor.fields.hidden = false;
        actor.swinging = false;
        actor.stand = f64::NEG_INFINITY;
        self.clamp_enemy_position(passenger);
        let [r0, r1, c0, c1] = self.grid.rect;
        let end = (end.0.clamp(r0, r1), end.1.clamp(c0, c1));
        let actor = &mut self.actors[passenger];
        actor.route = Route {
            start: actor.tile(),
            legs: vec![Leg::Move(end, true)],
            ..Default::default()
        };
    }

    /// Whether this enemy is an enemy-side map device (it neither walks nor holds the battle open).
    pub fn is_fixed_device_enemy(&self, i: usize) -> bool {
        self.actors[i].fixed_device
    }

    /// Iterate the current blocking list as JS does: individual releases splice it,
    /// while a full release replaces the list and existing iterations keep the old one.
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
        for j in held {
            if self.actors[j].blocker == Some(i) {
                self.unblock_from(j);
            }
        }
    }
    pub fn release(&mut self, i: usize) {
        self.unblock(i);
        self.release_held(i);
    }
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
        let s = &a.input;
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
        self.leaks.push(entry);
        if a.in_total {
            self.leaked_in_total += 1;
        }
        if a.counted {
            self.leaked += 1;
        }
        if !timeout {
            self.actors[i].fields.alive = false;
            self.actors[i].enemy_list_exit = Some(self.tick);
            self.release(i);
            self.notify_enemy_departure(i, DeathReason::Leak);
            self.dispatch_death(i, DeathReason::Leak, None, false);
            if let Some(events) = &mut self.match_events {
                events.push(json!(["enemyLeak", lpr]));
            }
        }
    }
    pub(super) fn advance(&mut self, i: usize, mut standing: bool) {
        if !self.actors[i].hidden && self.actors[i].flag(Flag::Attract) {
            if standing {
                self.actors[i].moving = false;
            } else {
                self.move_attracted(i);
            }
            return;
        }
        let mut budget = DT;
        for _ in 0..16 {
            if budget <= 1e-9 {
                return;
            }
            let a = &self.actors[i];
            let Some(leg) = a.route.legs.get(a.route.leg).cloned() else {
                self.leak(i, false);
                return;
            };
            match leg {
                Leg::Move(end, last) => {
                    if standing {
                        self.actors[i].moving = false;
                        return;
                    }
                    let version = self.grid.version;
                    if a.route.path.is_empty() || a.route.version != version {
                        let tile = a.tile();
                        let mut path = if a.enemy.as_ref().unwrap().flying {
                            vec![end]
                        } else {
                            self.grid.field_path(tile, end)
                        };
                        if path.is_empty() {
                            path.push(end);
                        } else if !a.enemy.as_ref().unwrap().flying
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
                        let dx = pc as f64 - a.x;
                        let dy = pr as f64 - a.y;
                        let d = hypot(dx, dy);
                        if d <= dist {
                            a.fields.x = pc as f64;
                            a.fields.y = pr as f64;
                            dist -= d;
                            a.route.point += 1;
                        } else {
                            a.fields.x += (dx / d) * dist;
                            a.fields.y += (dy / d) * dist;
                            dist = 0.;
                        }
                        if self.check_block(i) {
                            return;
                        }
                    }
                    budget = dist / speed;
                    let r = &mut self.actors[i].route;
                    if r.point < r.path.len() {
                        return;
                    }
                    if last && !self.pick_up_boss_portal(i) {
                        self.leak(i, false);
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
                }
                Leg::Hide => {
                    // Leaving the field ends the attack stand and any block.
                    if !self.actors[i].hidden {
                        self.actors[i].fields.hidden = true;
                        self.unblock(i);
                    }
                    self.actors[i].stand = f64::NEG_INFINITY;
                    standing = false;
                }
                Leg::Appear(p) => {
                    let a = &mut self.actors[i];
                    a.fields.hidden = false;
                    a.fields.x = p.1 as f64;
                    a.fields.y = p.0 as f64;
                }
            }
            let r = &mut self.actors[i].route;
            r.leg += 1;
            r.path.clear();
        }
    }
    pub fn remaining(&self, i: usize) -> f64 {
        let a = &self.actors[i];
        let route = &a.route;
        let mut tails = vec![];
        let mut start = route.start;
        for (n, l) in route.legs.iter().enumerate() {
            match *l {
                Leg::Move(end, _) => {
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
        if let Some(Leg::Move(end, _)) = route.legs.get(route.leg) {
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
