use super::*;
use hooks::StrikeProfile;
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(super) struct FlyingAttack {
    pub(super) kind: DamageType,
    scale: f64,
    hits: usize,
    impact: UnitImpact,
}

impl FlyingAttack {
    fn hit(self, battle: &mut Battle, source: usize, target: Option<usize>, (x, y): (f64, f64)) {
        if let Some(target) = target {
            battle.strike(
                source,
                target,
                self.kind,
                self.scale,
                self.hits,
                self.impact,
            );
            return;
        }
        let mut impact = self.impact;
        battle.read_splash_radius(source, &mut impact);
        if impact.splash > 0. {
            battle.on_attack_begin(source);
            let actor = &battle.actors[source];
            let amount = actor.s.atk * (self.scale * actor.mul(Attr::AtkScaleMul));
            battle.splash(source, None, (x, y), impact, self.kind, amount);
            battle.schedule_aftershocks(source, (x, y));
        }
        // resolveHit still calls the profile's hit callback when an arriving shot loses its target.
        impact.attack_scale = self.scale;
        battle.on_attack_landed(source, (x, y), impact);
    }
}

/// The originating attack and deployment are carried across every leg of a boomerang.
#[derive(Clone)]
pub struct ReturningAttack {
    source: usize,
    deployment: u32,
    damage: FlyingAttack,
    sent_back: Rc<Cell<bool>>,
}

/// Position of a return leg, retained through the tick in which it reaches home.
#[derive(Clone, Debug)]
pub struct ReturnProgress(Rc<Cell<((f64, f64), bool)>>);

impl ReturnProgress {
    pub fn position(&self) -> ((f64, f64), bool) {
        self.0.get()
    }
}

impl ReturningAttack {
    pub fn is_skill(&self) -> bool {
        self.damage.impact.is_skill()
    }

    pub fn attack_id(&self) -> Option<u32> {
        self.damage.impact.source_attack
    }

    pub fn home(&self, battle: &Battle) -> bool {
        let actor = &battle.actors[self.source];
        actor.alive && actor.seq == self.deployment
    }

    pub fn hit(&self, battle: &mut Battle, target: usize, point: (f64, f64)) {
        self.damage.hit(battle, self.source, Some(target), point);
    }

    pub fn come_back(&self, battle: &mut Battle, point: (f64, f64)) -> Option<ReturnProgress> {
        if !self.home(battle) || self.sent_back.replace(true) {
            return None;
        }
        let flight = self.clone();
        let progress = ReturnProgress(Rc::new(Cell::new((
            point,
            point == battle.actors[self.source].position(),
        ))));
        battle.projectile_from(
            self.source,
            point,
            self.source,
            3.75,
            true,
            move |battle, _, x, y| {
                if flight.home(battle) {
                    let out = &mut battle.actors[flight.source].boomerangs_out.1;
                    if *out > 0 {
                        *out -= 1;
                        battle.on_boomerang_caught(flight.source, &flight, (x, y));
                    }
                }
            },
        );
        if let Some(shot) = battle.shots.last_mut() {
            shot.return_progress = Some(progress.clone());
        }
        Some(progress)
    }
}

impl Shot {
    fn view(&self) -> hooks::ProjectileStep {
        hooks::ProjectileStep {
            id: self.id(),
            source: self.source,
            target: self.target,
            target_deployment: self.seq,
            x: self.x,
            y: self.y,
            target_x: self.tx,
            target_y: self.ty,
            speed: self.speed,
            age: self.age,
            max_age: self.max_age,
            speed_changeable: true,
            removable: self.removable,
            hit_dead: self.hit_dead,
        }
    }

    fn id(&self) -> u64 {
        match self.impact {
            ShotImpact::Attack { id, .. } | ShotImpact::Skill { id, .. } => id,
        }
    }
}

impl Actor {
    pub fn set_attack_timing(&mut self, cooldown: f64, stand_until: Option<f64>) {
        self.set_kit_cooldown(cooldown);
        if let Some(until) = stand_until {
            self.stand = self.stand.max(until);
        }
    }
}

impl Battle {
    /// Visit the current flights in dispatch order. Write speed and max_age or return false to remove the shot.
    pub fn edit_projectiles(&mut self, mut edit: impl FnMut(&mut hooks::ProjectileStep) -> bool) {
        self.shots.retain_mut(|shot| {
            let mut view = shot.view();
            if !edit(&mut view) {
                return false;
            }
            shot.speed = view.speed;
            shot.max_age = view.max_age;
            true
        });
    }

    pub(super) fn enemy_turn(&mut self, i: usize) {
        if self.actors[i].enemy_carrier.is_some() {
            self.actors[i].moving = false;
            return;
        }
        let now = self.time();
        let a = &mut self.actors[i];
        let unbalanced = now < a.unbalance_until - 1e-9;
        let d = a.enemy.clone().unwrap();
        let wave = d
            .ability
            .as_ref()
            .map_or_else(EnemyAttackProfile::default, |ability| {
                (self.registry.waves.attack_profile)(a, ability)
            });
        let prev = a.cd;
        let stunned = a.flag(Flag::Stun);
        if !stunned && !a.hidden && a.cd > 0. {
            a.cd = countdown(a.cd);
        }
        if a.swinging && (stunned || a.hidden || unbalanced) {
            a.swinging = false;
            a.swing.clear();
        }
        if !stunned && !a.hidden && !unbalanced {
            if wave.suppress || d.dmg_type == DamageType::None || a.s.atk <= 0. {
                // The reference clears the wind-up flag but retains the old target array.
                a.swinging = false;
            } else if a.flag(Flag::Fear)
                || a.flag(Flag::Disarm)
                || (a.flag(Flag::Tremble) && a.blocker.is_some())
            {
                a.swinging = false;
                a.swing.clear();
            }
        }
        let a = &self.actors[i];
        let radius = if let Some(radius) = wave.radius {
            radius
        } else if d.melee || wave.melee {
            0.
        } else {
            d.range_radius
        };
        let cycle = d.attack_timing.filter(|t| t.cycle);
        let wind = if cycle.is_none() {
            d.attack_swing(a.interval()).map_or(0., |(wind, _)| wind)
        } else {
            0.
        };
        let mut winding = false;
        if !stunned
            && !unbalanced
            && !a.hidden
            && !a.flag(Flag::Fear)
            && !a.flag(Flag::Disarm)
            && !(a.flag(Flag::Tremble) && a.blocker.is_some())
            && !wave.suppress
            && d.dmg_type != DamageType::None
            && a.s.atk > 0.
        {
            if d.dmg_type == DamageType::Heal {
                if a.cd <= 0. {
                    self.enemy_heal(i, d.range_radius);
                }
            } else if if cycle.is_some() {
                !a.swinging && a.cd > 0.
            } else {
                a.cd > wind + 1e-9
            } {
                self.actors[i].swinging = false;
                self.actors[i].swing.clear();
            } else {
                if !a.swinging {
                    let reach2 = (radius + 0.25) * (radius + 0.25) + 1e-9;
                    let near = |b: &Actor| {
                        let (dx, dy) = (b.x - a.x, b.y - a.y);
                        b.enemy.is_none()
                            && b.alive
                            && !b.hidden
                            && !b.device
                            && dx * dx + dy * dy <= reach2
                    };
                    let mut tg = vec![];
                    if let Some(bl) = a.blocker.filter(|_| !(radius > 0. && wave.block_free)) {
                        if radius > 0. {
                            for (j, b) in self.actors.iter().enumerate() {
                                if near(b) && (j == bl || self.enemy_can_target(i, j, true)) {
                                    tg.push(j);
                                }
                            }
                            if !tg.contains(&bl) && self.actors[bl].alive {
                                tg.push(bl);
                            }
                        } else if self.actors[bl].alive {
                            tg.push(bl);
                        }
                    } else if radius > 0. {
                        for (j, b) in self.actors.iter().enumerate() {
                            if near(b) && self.enemy_can_target(i, j, true) {
                                tg.push(j);
                            }
                        }
                    }
                    if d.no_air_targets || wave.no_air_targets || wave.ground_targets {
                        tg.retain(|&j| !self.actors[j].is_flying());
                    }
                    if wave.ground_targets {
                        tg.retain(|&j| self.grid.low(self.actors[j].tile()));
                    }
                    if let Some(t) = cycle.filter(|_| !tg.is_empty()) {
                        let iv = self.actors[i].interval();
                        let (strike, cast) = t.swing(iv);
                        let now = self.time();
                        let a = &mut self.actors[i];
                        a.cd = a.cd.max(iv);
                        a.cd_period = iv;
                        a.strike_tick = self.tick + t.strike_ticks(iv);
                        a.attack_state_until = now + strike + (cast - strike).max(t.min_post_delay);
                    } else if !tg.is_empty() && prev < wind {
                        self.actors[i].cd = wind;
                    }
                    self.actors[i].swinging = !tg.is_empty();
                    self.actors[i].swing = tg;
                }
                // model 2: _interuptIfTargetDead ends the wait once every locked target is dead (8-E3), clearing the
                // cooldown (9-B2 TARGET_DEAD in the pre-cast phase)
                if cycle.is_some_and(|t| t.interrupt)
                    && self.actors[i].swinging
                    && self.actors[i].swing.iter().all(|&j| !self.actors[j].alive)
                {
                    let a = &mut self.actors[i];
                    a.swinging = false;
                    a.swing.clear();
                    a.cd = 0.;
                    a.attack_state_until = f64::NEG_INFINITY;
                }
                if !self.actors[i].swing.is_empty() {
                    if if cycle.is_some() {
                        self.tick < self.actors[i].strike_tick
                    } else {
                        self.actors[i].cd > 0.
                    } {
                        winding =
                            radius > 0. && self.actors[i].blocker.is_none() && !d.attack_moves;
                    } else {
                        self.actors[i].swinging = false;
                        self.enemy_attack(i, radius, wave);
                    }
                }
            }
        }
        if !self.actors[i].alive {
            return;
        }
        if stunned && !self.actors[i].hidden {
            self.actors[i].stand = f64::NEG_INFINITY;
            self.check_block(i);
            return;
        }
        if let Some(blocker) = self.actors[i].blocker {
            let enemy = &self.actors[i];
            let ally = &self.actors[blocker];
            if !ally.alive
                || ally.hidden
                || ally.flag(Flag::NoBlock)
                || ally.flag(Flag::Sleep)
                || enemy.flag(Flag::Unblockable)
                || enemy.flag(Flag::Levitate)
                || enemy.flag(Flag::Fear)
            {
                self.unblock(i);
            } else {
                return;
            }
        }
        if !self.actors[i].hidden && self.check_block(i) {
            return;
        }
        if now < self.actors[i].pause_until {
            return;
        }
        if self.actors[i].flag(Flag::NoMove) {
            self.actors[i].moving = false;
            return;
        }
        if self.actors[i].flag(Flag::Fear) && !self.actors[i].hidden {
            if unbalanced || self.actors[i].flag(Flag::Unbalanced) {
                self.actors[i].moving = false;
            } else {
                self.move_feared(i);
            }
            return;
        }
        if self.actors[i].fear_move.take().is_some() {
            self.actors[i].route.path.clear();
        }
        let route_held = self.actors[i]
            .buffs
            .iter()
            .any(|buff| buff.hold_route_movement);
        self.advance(
            i,
            winding || unbalanced || route_held || self.actors[i].stand > now,
        );
    }
    fn enemy_attack(&mut self, i: usize, radius: f64, wave: EnemyAttackProfile) {
        let d = self.actors[i].enemy.clone().unwrap();
        let mut locked = std::mem::take(&mut self.actors[i].swing);
        let still = |b: &Self, j: usize| {
            b.actors[j].alive
                && ((b.actors[i].blocker == Some(j) && !(radius > 0. && wave.block_free))
                    || b.enemy_can_target(i, j, radius > 0.))
        };
        let mut tg: Vec<_> = locked.iter().copied().filter(|&j| still(self, j)).collect();
        if tg.is_empty() && self.actors[i].attack_cycle() {
            self.actors[i].cd = 0.;
            self.actors[i].attack_state_until = f64::NEG_INFINITY;
            return;
        }
        self.sort_enemy_attack_targets(i, &mut tg);
        self.on_enemy_attack_start(i, &mut tg);
        if !self.actors[i].alive || self.actors[i].flag(Flag::Stun) {
            return;
        }
        if self.interrupt_palsy(i, radius, d.attack_moves) {
            return;
        }
        let base_targets = wave.max_targets.unwrap_or(1) as f64;
        let max_targets =
            (base_targets + self.actors[i].add(Attr::MaxTargets).floor()).max(1.) as usize;
        tg.truncate(max_targets);

        // beforeAttack receives the original locks when every target disappeared during wind-up.
        if tg.is_empty() {
            std::mem::swap(&mut tg, &mut locked);
        }
        let mut profile = StrikeProfile {
            damage: d.dmg_type,
            attack_scale: 1.,
            heal_scale: 1.,
            element_heal_ratio: 0.,
            hits: 1,
            splash_radius: 0.,
            ranged: radius > 0.,
            projectile: Projectile::Orb,
            priority: None,
            max_targets,
            defer_hit: false,
            preserve_ammo: false,
            bonus_arts_scale: 0.,
        };
        self.on_before_attack(i, &mut tg, false, &mut profile);
        if tg.is_empty() || !self.actors[i].alive {
            return;
        }
        tg.retain(|&j| still(self, j));
        self.record_skill_attack(i);
        let volley = Some(self.actors[i].attacks);
        let deployments: Vec<_> = tg.iter().map(|&j| (j, self.actors[j].seq)).collect();
        let blocker = self.actors[i].blocker;
        let ranged_shot =
            profile.ranged && !(radius < 1. && blocker.is_some() && tg.first() == blocker.as_ref());
        for &j in &tg {
            if profile.defer_hit {
                continue;
            }
            let a = &self.actors[i];
            let t = &self.actors[j];
            let flight = profile
                .projectile
                .speed()
                .filter(|_| ranged_shot && hypot(a.x - t.x, a.y - t.y) > 0.75);
            if let Some(speed) = flight {
                let mut impact = UnitImpact::default();
                impact.source_attack = volley;
                impact.splash = profile.splash_radius;
                self.launch(
                    i,
                    j,
                    speed,
                    profile.attack_scale,
                    profile.damage,
                    profile.hits,
                    impact,
                );
            } else if (a.alive || ranged_shot) && t.alive {
                for _ in 0..profile.hits {
                    if !self.actors[j].alive {
                        break;
                    }
                    self.attack_damage_with_skill(
                        i,
                        j,
                        profile.damage,
                        self.actors[i].s.atk * profile.attack_scale,
                        AttackPath::Melee,
                        false,
                        volley,
                    );
                }
            }
        }
        self.on_attack(i, &tg, false, Some(&deployments));
        if !self.actors[i].attack_cycle() {
            // the earlier rule: the cooldown restarts at the strike (model 2 set it as the cast started)
            self.actors[i].cd = self.actors[i].interval();
        }
        // The stand after the hit uses the interval as it is now: the hit itself may have
        // changed the attacker's speed.
        let iv = self.actors[i].interval();
        let rest = if d.attack_moves {
            0.
        } else {
            d.attack_swing(iv).map_or(0.35, |(_, rest)| rest)
        };
        self.actors[i].stand = self.time() + rest;
    }
    pub fn sort_enemy_attack_targets(&self, i: usize, tg: &mut [usize]) {
        tg.sort_by(|&j, &k| {
            let a = &self.actors[j];
            let b = &self.actors[k];
            let bl = self.actors[i]
                .blocker
                .filter(|_| !self.enemy_ignores_blocker(i));
            let order = |u: &Actor| {
                if u.aggro != 0 {
                    u.aggro
                } else {
                    i64::from(u.seq)
                }
            };
            (Some(j) != bl)
                .cmp(&(Some(k) != bl))
                .then(targeting::diff(b.s.taunt, a.s.taunt))
                .then(order(b).cmp(&order(a)))
        });
    }

    /// Whether an enemy may select an allied unit; `ranged` adds the concealment rules.
    fn enemy_ignores_blocker(&self, i: usize) -> bool {
        let a = &self.actors[i];
        a.enemy_ability()
            .is_some_and(|ability| (self.registry.waves.attack_profile)(a, ability).block_free)
    }
    pub fn enemy_can_target(&self, i: usize, j: usize, ranged: bool) -> bool {
        let a = &self.actors[j];
        if a.enemy.is_some() || !a.alive || a.hidden || a.device {
            return false;
        }
        if a.flag(Flag::Untargetable) || a.flag(Flag::Sleep) {
            return false;
        }
        if ranged
            && (a.flag(Flag::Stealth) || a.flag(Flag::Camou))
            && (self.actors[i].blocker != Some(j) || self.enemy_ignores_blocker(i))
        {
            return false;
        }
        !a.flag(Flag::Liftoff) || self.actors[i].is_flying()
    }
    /// Kit projectile fired from an actor or a previous landing point.
    pub fn projectile_from(
        &mut self,
        source: usize,
        from: (f64, f64),
        target: impl Into<EnemyShotTarget>,
        speed: f64,
        hit_dead: bool,
        on_hit: impl Fn(&mut Battle, Option<usize>, f64, f64) + 'static,
    ) -> u64 {
        let id = self.enemy_projectile(source, target.into(), speed, hit_dead, on_hit);
        let shot = self
            .shots
            .last_mut()
            .expect("enemy_projectile appended a shot");
        (shot.x, shot.y) = from;
        id
    }

    pub(super) fn launch(
        &mut self,
        i: usize,
        j: usize,
        speed: f64,
        scale: f64,
        kind: DamageType,
        hits: usize,
        mut impact: unit_runtime::UnitImpact,
    ) {
        let a = &self.actors[i];
        impact.path = AttackPath::Ranged;
        self.next_skill_shot += 1;
        self.shots.push(Shot {
            source: Some(i),
            removable: true,
            hit_dead: impact.splash > 0.,
            tx: self.actors[j].x,
            ty: self.actors[j].y,
            a: i,
            target: Some(j),
            seq: self.actors[j].seq,
            x: a.x,
            y: a.y,
            speed,
            base_speed: speed,
            age: 0.,
            max_age: DEFAULT_PROJECTILE_AGE,
            return_progress: None,
            sweep: None,
            impact: ShotImpact::Attack {
                id: self.next_skill_shot,
                damage: FlyingAttack {
                    kind,
                    scale,
                    hits,
                    impact,
                },
            },
        });
    }

    fn throw_boomerang(
        &mut self,
        source: usize,
        target: usize,
        speed: f64,
        mut damage: FlyingAttack,
    ) {
        let actor = &mut self.actors[source];
        let deployment = actor.seq;
        if actor.boomerangs_out.0 != deployment {
            actor.boomerangs_out = (deployment, 0);
        }
        actor.boomerangs_out.1 += 1;
        let from = actor.position();
        damage.impact.path = AttackPath::Ranged;
        let flight = ReturningAttack {
            source,
            deployment,
            damage,
            sent_back: Rc::new(Cell::new(false)),
        };
        self.projectile_from(
            source,
            from,
            target,
            speed,
            true,
            move |battle, target, x, y| {
                let point = (x, y);
                if target.is_some() || flight.damage.impact.splash > 0. {
                    flight.damage.hit(battle, source, target, point);
                }
                if !flight.home(battle) {
                    return;
                }
                let mut handled = false;
                battle.on_boomerang_onward(source, &flight, target, point, &mut handled);
                if !handled {
                    flight.come_back(battle, point);
                }
            },
        );
    }

    fn read_splash_radius(&self, source: usize, impact: &mut UnitImpact) {
        if impact.live_splash {
            impact.splash = self.actors[source]
                .op
                .as_ref()
                .unwrap()
                .profile
                .splash_radius;
        }
    }

    pub(super) fn strike(
        &mut self,
        i: usize,
        j: usize,
        kind: DamageType,
        scale: f64,
        hits: usize,
        mut impact: unit_runtime::UnitImpact,
    ) {
        self.on_attack_begin(i);
        let c = self.actors[i].op.clone();
        impact.attack_scale = scale;
        impact.main_target = Some(j);
        let scale = scale * self.actors[i].mul(Attr::AtkScaleMul);
        let profile_scale = self.unit_attack_scale(i, j, impact);
        let reinforcement_scale = self.reinforcement_scale(i, j);
        let atk = self.actors[i].s.atk;
        let funnel = self.unit_funnel_scale(i, j, impact);
        let hits = c
            .as_ref()
            .filter(|_| !impact.is_skill())
            .and_then(|unit| unit.attack_hit_count)
            .map_or(hits, |count| count(self.actors[i].content(), hits));
        let hits = self.unit_hit_count(i, j, hits);
        let body_hits = match impact.funnel {
            Some(unit_runtime::FunnelImpact::Primary) => impact
                .funnel_body_hits
                .map_or(1, std::num::NonZeroUsize::get),
            Some(unit_runtime::FunnelImpact::Secondary) => 0,
            Some(unit_runtime::FunnelImpact::Released) | None => hits,
        };
        let released = matches!(impact.funnel, Some(unit_runtime::FunnelImpact::Released));
        let profile_scale = if released {
            profile_scale * funnel.unwrap_or(1.)
        } else {
            profile_scale
        };
        for _ in 0..body_hits {
            if !self.actors[j].alive {
                break;
            }
            let mut amt = atk * scale * profile_scale;
            let mut stun = None;
            // tier1.js onHitBy only forwards damage against enemies.
            if let Some(c) = c.as_ref().filter(|_| self.actors[j].is_enemy()) {
                let a = &self.actors[i];
                let t = &self.actors[j];
                let (dy, dx) = (t.y.round() - a.y, t.x.round() - a.x);
                let front = match a.dir.as_str() {
                    "LEFT" => dx == -1. && dy == 0.,
                    "UP" => dx == 0. && dy == 1.,
                    "DOWN" => dx == 0. && dy == -1.,
                    _ => dx == 1. && dy == 0.,
                };
                for talent in &c.talents {
                    if let Some(s) = talent.outgoing_hit(
                        &mut amt,
                        t.hp.get() / t.s.hp,
                        t.blocker.is_some(),
                        true,
                        front,
                        &mut self.rng,
                    ) {
                        stun = Some(s);
                    }
                }
            }
            impact.main_damage_dealt += self.attack_damage_with_skill(
                i,
                j,
                kind,
                amt * reinforcement_scale,
                impact.path,
                impact.is_skill(),
                impact.source_attack,
            );
            if let Some(s) = stun {
                self.status(i, j, Status::Stun, s);
            }
        }
        if let Some(addition) = funnel.filter(|_| !released) {
            for _ in 0..hits {
                if !self.actors[j].alive {
                    break;
                }
                let mut damage =
                    DamageEvent::new(Some(i), kind, atk * scale * profile_scale * addition);
                damage.attack_type = AttackType::Addition;
                damage.is_skill = impact.is_skill();
                damage.source_attack = impact.source_attack;
                damage.tags = vec!["addition", "funnel"];
                self.deal_damage(j, damage);
            }
        }
        if let Some(c) = &c {
            let skill_status = c
                .skill
                .as_ref()
                .filter(|_| impact.is_skill())
                .and_then(|skill| skill.attack.hit_status.as_ref());
            if let Some(s) = skill_status.or(c.profile.status.as_ref())
                && self.actors[j].alive
            {
                self.status(i, j, s.status, s.duration);
            }
        }
        self.on_main_attack_hit(i, j, impact);
        self.read_splash_radius(i, &mut impact);
        if impact.splash > 0. {
            let (x, y) = (self.actors[j].x, self.actors[j].y);
            self.splash(i, Some(j), (x, y), impact, kind, atk * scale);
        }
        if let Some(chain) = impact.chain {
            self.chain_damage(i, j, kind, atk * scale, chain, impact.source_attack);
        }
        self.schedule_aftershocks(i, self.actors[j].position());
        self.on_attack_hit(i, j, impact);
        self.on_attack_landed(i, self.actors[j].position(), impact);
    }
    pub fn record_skill_attack(&mut self, unit: usize) {
        let now = self.time();
        self.actors[unit].record_attack(now);
    }

    pub fn emit_skill_attack(&mut self, unit: usize, targets: &[usize]) {
        self.on_attack(unit, targets, true, None);
    }

    /// One tick of the skill clock: content tick, duration, time recovery, then the automatic cast rules.
    fn skill_tick(&mut self, i: usize, k: &SkillContent) {
        let now = self.time();
        let a = &mut self.actors[i];
        if a.sp > a.sp_cost(k) {
            a.normalize_sp(k);
        }
        let timed = matches!(
            k.kind,
            SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
        );
        if self.actors[i].active {
            self.on_skill_tick(i, k);
            // The reference finishes this clock step even if onTick ended the skill.
            if matches!(k.kind, SkillKind::Duration | SkillKind::Ammo)
                && self.actors[i].time_left.is_finite()
            {
                self.actors[i].fields.time_left -= DT;
                if self.actors[i].time_left <= 1e-9 && self.actors[i].active {
                    self.end_skill(i);
                }
            }
        }
        let a = &self.actors[i];
        if k.sp_type == SpType::Time && !(a.active && timed) && a.alive {
            let rate = a.s.sp_rate;
            if rate > 0. {
                self.gain_skill_points(i, rate * DT, SpSource::Time, SpGainOptions::default());
            }
        }
        // Official: cast only by the battle's poll (official_poll_pass)
        if k.manual && self.actors[i].skill_trigger(k).0 == SkillTrigger::Official {
            return;
        }
        let a = &self.actors[i];
        if !a.alive || a.flag(Flag::Stun) {
            return;
        }
        let pending = a.active && matches!(k.kind, SkillKind::Instant | SkillKind::Charges);
        if pending
            && k.trigger_allies
            && a.skill_trigger(k).0 != SkillTrigger::SkillRange
            && !self.ally_trigger_satisfied(i, k)
        {
            self.end_skill(i);
            let a = &mut self.actors[i];
            a.charges = (a.charges + 1).min(k.charges);
            if a.charges >= k.charges {
                a.sp = a.sp_cost(k);
            }
        }
        let a = &self.actors[i];
        if !a.ready(k, now, false) {
            return;
        }
        if !timed && !k.attack.enabled && now < a.next_cast - 1e-9 {
            return;
        }
        match self.tick_rule_satisfied(i, k) {
            Some(true) => {
                self.activate(i, k);
            }
            Some(false) => {}
            None => {
                let c = self.actors[i].op.clone().unwrap();
                if self.actors[i].skill_trigger(k).0 == SkillTrigger::Default
                    && (c.profile.no_attack || c.profile.no_attack_unless_skill)
                {
                    self.sync_range(i);
                    if self.default_condition(i, k, None) {
                        self.activate(i, k);
                    }
                }
            }
        }
    }
    pub(super) fn official_poll_pass(&mut self) {
        let tick = self.tick;
        if tick == 0 || tick % AUTO_CAST_POLL_TICKS != 0 {
            return;
        }
        let mut units = std::mem::take(&mut self.poll_units);
        units.clear();
        units.extend((0..self.actors.len()).filter(|&i| {
            let a = &self.actors[i];
            a.alive
                && a.op
                    .as_ref()
                    .and_then(|c| c.skill.as_ref())
                    .is_some_and(|k| k.manual && a.skill_trigger(k).0 == SkillTrigger::Official)
        }));
        units.sort_by_key(|&i| {
            let a = &self.actors[i];
            (
                a.field_owner.unwrap_or(usize::MAX),
                a.poll_seq.unwrap_or(i64::MAX),
                a.seq,
            )
        });
        let mut done: Vec<Option<usize>> = Vec::new();
        for &i in &units {
            let player = self.actors[i].field_owner;
            if done.contains(&player) || !self.actors[i].alive {
                continue;
            }
            let c = self.actors[i].op.clone().unwrap();
            if self.official_poll(i, c.skill.as_ref().unwrap()) {
                done.push(player);
            }
        }
        self.poll_units = units;
    }
    fn official_poll(&mut self, i: usize, k: &SkillContent) -> bool {
        if let Some(block) = self.actors[i].poll_block {
            if block > 0 {
                self.actors[i].poll_block = Some(block - 1);
                return false;
            }
            self.actors[i].poll_block = None;
        }
        let now = self.time();
        let a = &self.actors[i];
        let timed = matches!(
            k.kind,
            SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
        );
        if !a.alive
            || !a.ready(k, f64::INFINITY, false)
            || (!timed && !k.attack.enabled && now < a.next_cast - 1e-9)
        {
            return false;
        }
        let mut synced = false;
        let mut hit = false;
        for &cond in &k.trigger_conditions {
            if !synced && Self::official_needs_attack(k, cond) {
                self.sync_range(i);
                synced = true;
            }
            if self.official_condition(i, k, cond) {
                hit = true;
                break;
            }
        }
        if hit && self.activate(i, k) {
            self.actors[i].poll_block = Some(AUTO_CAST_BLOCK_POLLS);
            return true;
        }
        false
    }
    /// The cast that precedes an attack for skills without a tick rule.
    fn about_to_attack(&mut self, i: usize, k: &SkillContent) -> bool {
        let now = self.time();
        if !self.actors[i].ready(k, now, false)
            || self.actors[i].skill_trigger(k).0 != SkillTrigger::Default
        {
            return false;
        }
        if k.trigger_allies {
            if !self.ally_trigger_satisfied(i, k) {
                return false;
            }
        } else {
            self.sync_range(i);
            if !self.default_condition(i, k, None) {
                return false;
            }
        }
        self.before_attack = true;
        let activated = self.activate(i, k);
        self.before_attack = false;
        activated
    }
    fn store_energy(&mut self, i: usize) {
        let actor = &mut self.actors[i];
        let c = actor.op.as_ref().unwrap();
        let stored = match c.store_energy {
            Some(store) => store(self, i),
            None => actor.unit_runtime_store(c.profile.stored_energy_cap),
        };
        if stored {
            let actor = &mut self.actors[i];
            actor.cd = actor.cd.max(actor.interval());
        }
    }
    pub(super) fn ally_turn(&mut self, i: usize) {
        let c = self.actors[i].op.clone().unwrap();
        if let Some(k) = &c.skill {
            self.skill_tick(i, k);
        }
        if !self.actors[i].alive {
            return;
        }
        let stunned = self.actors[i].flag(Flag::Stun);
        if self.actors[i].cd > 0. && !stunned {
            self.actors[i].cd = countdown(self.actors[i].cd);
        }
        if !self.actors[i].held.is_empty() {
            self.enforce_capacity(i);
        }
        // the cast's rest is over (struck, attack state ended): its end — ON_AFTER_ATTACK
        if self.actors[i].cast_open.is_some()
            && !self.actors[i].windup_on
            && self.time() >= self.actors[i].attack_state_until - 1e-9
        {
            self.end_attack_cast(i);
        }
        if stunned {
            self.cancel_windup(i);
            self.end_attack_cast(i);
            self.actors[i].attack_streak = None;
            return;
        }
        self.sync_range(i);
        if self.actors[i].begin_left > 0. {
            self.cancel_windup(i);
            self.end_attack_cast(i);
            self.actors[i].attack_streak = None;
            return;
        }
        // may not attack (AttackState.OnTick: !canUseAtkOrCbt — disarm — or !hasAttack — the attack switched off): out
        // of the attack state, the cast interrupted before its strike, the cooldown keeps its progress (review Astra-6 P1)
        if self.actors[i].flag(Flag::Disarm) || self.no_attack(i) {
            self.cancel_windup(i);
            self.end_attack_cast(i);
            self.actors[i].attack_streak = None;
        }
        if self.actors[i].windup_on && !self.windup_tick(i) {
            return;
        }
        if self.no_attack(i) || self.actors[i].flag(Flag::Disarm) || self.actors[i].cd > 0. {
            return;
        }
        if !self.unit_can_attack(i) {
            // ready with no valid target: back to idle, out of the attack state [ASSUMED: only noticed when ready]
            self.actors[i].attack_streak = None;
            if c.profile.stored_energy_cap > 0 {
                self.actors[i].had_target = Some(false);
                self.store_energy(i);
            }
            return;
        }
        let (mut targets, mut melee) = self.target_selection(i);
        let ally_cast = match &c.skill {
            Some(k) if targets.is_empty() && k.trigger_allies => self.about_to_attack(i, k),
            _ => false,
        };
        if ally_cast {
            if self.actors[i].begin_left > 0. {
                return;
            }
            if self.no_attack(i)
                || !self.actors[i].alive
                || !self.attack_allowed(i, AttackCheck::AfterSkill)
            {
                return;
            }
            (targets, melee) = self.target_selection(i);
        } else if targets.is_empty() && !self.heals(i) && !c.profile.all_in_range {
            let aim = self.attack_aim(i);
            targets = self.actors[i]
                .commit
                .iter()
                .copied()
                .filter(|&j| {
                    self.can_target_enemy(j, aim) && self.attack_allowed(i, AttackCheck::Target(j))
                })
                .collect();
        }
        if targets.is_empty() {
            self.actors[i].had_target = Some(false);
            self.actors[i].attack_streak = None;
            self.store_energy(i);
            return;
        }
        self.actors[i].had_target = Some(true);
        if let Some(k) = &c.skill {
            if self.about_to_attack(i, k) {
                if self.actors[i].begin_left > 0. {
                    return;
                }
                if self.no_attack(i)
                    || !self.actors[i].alive
                    || !self.attack_allowed(i, AttackCheck::AfterSkill)
                {
                    return;
                }
                (targets, melee) = self.target_selection(i);
                if targets.is_empty() {
                    self.store_energy(i);
                    return;
                }
            }
        }
        if let Some(t) = self.windup_record(i) {
            self.cast_windup(i, t, targets, melee);
        } else {
            self.perform_ally_attack(i, targets, melee);
        }
    }
    fn cast_windup(
        &mut self,
        i: usize,
        t: simcore_model::wave_content::AttackTiming,
        mut targets: Vec<usize>,
        melee: bool,
    ) -> bool {
        // a cast still open (its rest longer than the interval) ends before the next starts
        self.end_attack_cast(i);
        let prepared = self.prepare_ally_attack(i, &mut targets, melee);
        // the targets are taken after OnBeforeAttack (_StartAttack): the target-choosing kits' hook
        if !targets.is_empty() && self.actors[i].alive {
            self.select_attack_targets(i, &mut targets);
        }
        if targets.is_empty() || !self.actors[i].alive {
            return false;
        }
        self.start_windup(i, t, targets, melee, prepared);
        true
    }
    /// The operator's normal attack record for its current state (definition `attackWindup`, model 2): its active
    /// skill's when the skill changes the attack (None there: that attack strikes at once), else the default mode's;
    /// the Back skeleton's clip when it faces UP [ASSUMED: UP is the face the client turns to the back, 8-E4].
    fn windup_record(&self, i: usize) -> Option<simcore_model::wave_content::AttackTiming> {
        let a = &self.actors[i];
        let c = a.op.as_ref()?;
        let w = c.attack_windup.as_ref()?;
        let skill = c
            .skill
            .as_ref()
            .filter(|_| a.active)
            .and_then(|k| w.skills.iter().find(|(id, _)| *id == k.id));
        let t = match skill {
            Some((_, t)) => (*t)?,
            None => w.default?,
        };
        let t = t.facing(a.dir == "UP");
        Some(if a.attack_streak == Some(a.seq) {
            t.continued()
        } else {
            t
        })
    }
    fn start_windup(
        &mut self,
        i: usize,
        t: simcore_model::wave_content::AttackTiming,
        targets: Vec<usize>,
        melee: bool,
        prepared: PreparedAttack,
    ) {
        let iv = self.actors[i].interval();
        let (strike, cast) = t.swing(iv);
        let ticks = t.strike_ticks(iv);
        let now = self.time();
        let tick = self.tick;
        let a = &mut self.actors[i];
        a.cd = a.cd.max(iv);
        a.cd_period = iv;
        a.strike_tick = tick + ticks;
        a.attack_state_until = now + strike + (cast - strike).max(t.min_post_delay);
        a.swing = targets;
        a.swinging = true;
        let three = t
            .three_playback(iv)
            .map(|(fb, speed, timeout)| ThreePlayback {
                timing: t,
                cast_tick: tick,
                iv,
                fb,
                timeout,
                speed,
                anim: 0.,
                anim_tick: tick + fb,
            });
        let w = Windup {
            melee,
            prepared,
            interrupt: t.interrupt,
            seq: a.seq,
            select: t.select,
            three,
        };
        a.cast_open = Some(a.seq);
        a.attack_streak = Some(a.seq);
        self.set_windup(i, Some(w));
        if ticks == 0 {
            self.windup_tick(i);
        }
    }
    /// A wind-up under way: true once it is over (struck, or ended without a target), false while it runs on.
    fn windup_tick(&mut self, i: usize) -> bool {
        let Some(w) = self.windup(i) else { return true };
        if w.seq != self.actors[i].seq || !self.actors[i].alive {
            self.cancel_windup(i);
            return true;
        }
        if let Some(p) = w.three
            && (self.actors[i].interval() - p.iv).abs() > 1e-12
        {
            self.three_rescale(i, p);
        }
        // _interuptIfTargetDead: the wait ends once every locked target is dead (8-E3) — TARGET_DEAD in the pre-cast phase
        let lost = w.interrupt && !self.actors[i].swing.iter().any(|&j| self.actors[j].alive);
        if !lost && self.tick < self.actors[i].strike_tick {
            return false;
        }
        // the wind-up is over; the attack state runs on to the cast's end (8-B5) — not cancel_windup, which cuts it.
        // The locked targets still alive, in their order (the swing itself is left empty, as before)
        self.set_windup(i, None);
        let a = &mut self.actors[i];
        a.swinging = false;
        let mut live = std::mem::take(&mut a.swing);
        live.retain(|&j| self.actors[j].alive);
        let targets =
            if lost || !(w.select == 1 || w.select == 3 || (w.select == 2 && live.is_empty())) {
                live
            } else {
                let (mut t, _) = self.target_selection(i);
                t.retain(|&j| self.actors[j].alive);
                if !t.is_empty() {
                    self.select_attack_targets(i, &mut t);
                }
                t
            };
        if lost
            || targets.is_empty()
            || !self.ally_attack_with(i, targets, w.melee, false, None, Some(w.prepared))
        {
            self.actors[i].cd = 0.;
            self.actors[i].attack_state_until = f64::NEG_INFINITY;
            // TARGET_DEAD: the cast ends here
            self.end_attack_cast(i);
        }
        true
    }
    /// The engine selected an operator's attack targets (the cast, a strike's reselect): the target-choosing kits' hook
    /// on them; the living ones stay.
    fn select_attack_targets(&mut self, i: usize, targets: &mut Vec<usize>) {
        self.on_select_attack_targets(i, targets);
        targets.retain(|&j| self.actors[j].alive);
    }
    pub fn interrupt_attack(&mut self, i: usize) {
        self.cancel_windup(i);
        self.end_attack_cast(i);
        self.actors[i].start_attack_interval();
    }
    /// 2c group G1 — the normal attack fired at targets a kit picks in place of the attack search (塞雷娅-like fallbacks:
    /// 凯尔希·思衡托 S2 and 玛恩纳 S2 on an ally, 流明 on an abnormal ally): it is the unit's attack ability, so with a model-2
    /// record it is a cast — the cooldown set full now, the strike after the wind-up (windup_tick) [ASSUMED: the
    /// unit's current attack record; the prefab's alternative selector plays the same clip]; without one it strikes at
    /// once and restarts the interval, as before. False when nothing was attacked (no target, or the old strike failed).
    pub fn begin_attack(&mut self, i: usize, targets: &[usize]) -> bool {
        if targets.is_empty()
            || !self
                .actors
                .get(i)
                .is_some_and(|a| a.alive && a.op.is_some())
        {
            return false;
        }
        if let Some(t) = self.windup_record(i) {
            return self.cast_windup(i, t, targets.to_vec(), false);
        }
        self.end_attack_cast(i);
        let ok = self.force_attack(i, Some(targets), false);
        if ok {
            self.actors[i].start_attack_interval();
            self.on_attack_end(i);
        }
        ok
    }
    /// The operator's wind-up under way (Battle::windups).
    fn windup(&self, i: usize) -> Option<Windup> {
        if self.actors[i].windup_on {
            self.windups.get(i).copied().flatten()
        } else {
            None
        }
    }
    /// Set or clear an operator's wind-up (the table grows on the first one set at that index).
    pub(crate) fn set_windup(&mut self, i: usize, w: Option<Windup>) {
        if self.windups.len() <= i {
            if w.is_none() {
                self.actors[i].windup_on = false;
                return;
            }
            self.windups.resize(i + 1, None);
        }
        self.windups[i] = w;
        self.actors[i].windup_on = w.is_some();
    }
    /// Drop a wind-up (interrupted, or its unit left): the cooldown is left as it is.
    pub(crate) fn cancel_windup(&mut self, i: usize) {
        if self.actors[i].windup_on {
            self.set_windup(i, None);
            let a = &mut self.actors[i];
            a.swinging = false;
            a.swing.clear();
            a.attack_state_until = f64::NEG_INFINITY;
        }
    }
    pub(super) fn perform_ally_attack(&mut self, i: usize, targets: Vec<usize>, melee: bool) {
        self.end_attack_cast(i);
        let struck = self.ally_attack(i, targets, melee, false, None);
        self.actors[i].cd = self.actors[i].cd.max(self.actors[i].interval());
        // no wind-up: the cast ends on the strike's tick
        if struck {
            self.on_attack_end(i);
        }
    }
    fn three_rescale(&mut self, i: usize, mut p: ThreePlayback) {
        let iv = self.actors[i].interval();
        let now = self.tick;
        let Some((_, speed, _)) = p.timing.three_playback(iv) else {
            return;
        };
        let start = p.cast_tick + p.fb;
        p.iv = iv;
        if let Some(event) = p.timing.event.map(|e| e as f32) {
            let strike = if now < start {
                p.speed = speed;
                Some(start + simcore_model::wave_content::event_steps_from(event, 0., speed))
            } else if speed < p.speed && p.timing.three.is_some_and(|t| t.fix_slow) {
                p.anim = simcore_model::wave_content::advance_animation(
                    p.anim,
                    p.speed,
                    now.saturating_sub(p.anim_tick),
                );
                p.anim_tick = now;
                p.speed = speed;
                Some(now + simcore_model::wave_content::event_steps_from(event, p.anim, speed))
            } else {
                None
            };
            if let Some(strike) = strike {
                let strike = strike.min(p.cast_tick + p.timeout);
                let end = self.time() + f64::from(strike.saturating_sub(now)) / 30.;
                let a = &mut self.actors[i];
                a.strike_tick = strike;
                a.attack_state_until = a.attack_state_until.max(end);
            }
        }
        if let Some(Some(w)) = self.windups.get_mut(i) {
            w.three = Some(p);
        }
    }
    /// The open model-2 cast ends (Ability.FinishIfNot, any reason): the attack-end hook, unless the unit left or died
    /// meanwhile [ASSUMED: a cast cut by the unit's removal is not reported].
    fn end_attack_cast(&mut self, i: usize) {
        if let Some(seq) = self.actors[i].cast_open.take() {
            // the cast is over: so is the attack state, the rest after the strike included (an interruption then)
            self.actors[i].attack_state_until = f64::NEG_INFINITY;
            if seq == self.actors[i].seq && self.actors[i].alive {
                self.on_attack_end(i);
            }
        }
    }

    /// Battle.forceAttack: no cooldown check or restart, normal events and optional ammo consumption.
    pub fn force_attack(&mut self, i: usize, targets: Option<&[usize]>, no_ammo: bool) -> bool {
        if !self
            .actors
            .get(i)
            .is_some_and(|a| a.alive && a.op.is_some())
        {
            return false;
        }
        let (targets, melee) =
            targets.map_or_else(|| self.target_selection(i), |v| (v.to_vec(), false));
        !targets.is_empty() && self.ally_attack(i, targets, melee, no_ammo, None)
    }

    pub(super) fn ally_attack(
        &mut self,
        i: usize,
        targets: Vec<usize>,
        melee: bool,
        no_ammo: bool,
        recovery: Option<(f64, &mut Vec<usize>)>,
    ) -> bool {
        self.ally_attack_with(i, targets, melee, no_ammo, recovery, None)
    }
    /// The operator attack's profile and the attack hooks (`on_before_attack`) on TARGETS, which keep the living ones.
    fn prepare_ally_attack(
        &mut self,
        i: usize,
        targets: &mut Vec<usize>,
        melee: bool,
    ) -> PreparedAttack {
        let c = self.actors[i].op.clone().unwrap();
        let p = &c.profile;
        let sk = c.skill.as_ref().filter(|_| self.actors[i].active);
        let at = sk.map(|k| &k.attack);
        let impacts = [self.unit_impact(i, 0), self.unit_impact(i, 1)];
        let is_skill = impacts[0].is_skill();
        let mut profile = StrikeProfile {
            damage: at.and_then(|a| a.damage).unwrap_or(p.damage),
            attack_scale: at.and_then(|a| a.attack_scale).unwrap_or(1.),
            heal_scale: at.and_then(|a| a.heal_scale).unwrap_or(1.),
            element_heal_ratio: p.element_heal_ratio,
            // effectiveProfile copies base fields when it applies a skill override.
            hits: at.and_then(|a| a.hits).unwrap_or_else(|| {
                c.attack_hit_count
                    .filter(|_| is_skill)
                    .map_or(p.hits, |count| count(self.actors[i].content(), p.hits))
            }),
            projectile: at.and_then(|a| a.projectile).unwrap_or(p.projectile),
            ranged: p.attack == "ranged" && !melee,
            splash_radius: if melee && !at.is_some_and(|attack| attack.fortress_melee_splash) {
                0.
            } else {
                impacts[0].splash
            },
            priority: sk.and_then(|s| s.target_priority).or(p.priority),
            max_targets: sk.and_then(|s| s.max_targets).unwrap_or(p.max_targets),
            defer_hit: false,
            preserve_ammo: false,
            bonus_arts_scale: 0.,
        };
        self.on_before_attack(i, targets, is_skill, &mut profile);
        targets.retain(|&j| self.actors[j].alive);
        PreparedAttack {
            profile,
            impacts,
            is_skill,
            skill_live: sk.is_some(),
        }
    }
    /// The attack on TARGETS: PREPARED is what the hooks made of it at a model-2 cast (no hooks now); None runs them here.
    pub(super) fn ally_attack_with(
        &mut self,
        i: usize,
        mut targets: Vec<usize>,
        melee: bool,
        no_ammo: bool,
        mut recovery: Option<(f64, &mut Vec<usize>)>,
        prepared: Option<PreparedAttack>,
    ) -> bool {
        let immediate = prepared.is_none();
        let PreparedAttack {
            profile,
            impacts,
            is_skill,
            skill_live,
        } = match prepared {
            Some(prepared) => prepared,
            None => self.prepare_ally_attack(i, &mut targets, melee),
        };
        // an immediate strike is its own cast: the target-choosing hook runs on it too (as cast_windup does)
        if immediate && !targets.is_empty() && self.actors[i].alive {
            self.select_attack_targets(i, &mut targets);
        }
        targets.retain(|&j| self.actors[j].alive);
        if targets.is_empty() || !self.actors[i].alive {
            return false;
        }
        let c = self.actors[i].op.clone().unwrap();
        let p = &c.profile;
        let at = c.skill.as_ref().filter(|_| skill_live).map(|k| &k.attack);
        self.actors[i].last_attack_at = self.time();
        let kind = profile.damage;
        let scale = profile.attack_scale;
        let energy = if kind == DamageType::Heal {
            0
        } else {
            self.unit_release_energy(i)
        };
        self.actors[i].attacks += 1;
        let volley = self.actors[i].attacks;
        self.unit_dispatch_released_funnel(i, targets.first().copied());
        for (index, &j) in targets.iter().enumerate() {
            let mut impact = impacts[index.min(1)];
            impact.source_attack = Some(volley);
            impact.splash = profile.splash_radius;
            impact.live_splash = !is_skill && !melee && impact.splash == p.splash_radius;
            impact.bonus_arts_scale = profile.bonus_arts_scale;
            impact.energy = if index == 0 { energy } else { 0 };
            let hits = profile.hits + impact.energy;
            if kind == DamageType::Heal {
                let mut amt = self.actors[i].s.atk * scale * profile.heal_scale;
                if let Some(far) = p.far_heal_scale {
                    let ((r0, c0), (r1, c1)) = (self.actors[i].tile(), self.actors[j].tile());
                    if (r1 - r0).abs().max((c1 - c0).abs()) > 2 {
                        amt *= far;
                    }
                }
                if profile.element_heal_ratio != 0. {
                    self.heal_element(j, self.actors[i].s.atk * profile.element_heal_ratio, None);
                }
                if p.heal_chain.is_some() {
                    if let Some((duration, healed)) = &mut recovery {
                        let base = amt * self.actors[i].mul(Attr::AtkScaleMul);
                        for target in self.heal_sequence(i, j, base) {
                            if !healed.contains(&target) {
                                self.status(i, target, Status::Camou, *duration);
                                healed.push(target);
                            }
                        }
                    } else {
                        self.heal_sequence(i, j, amt);
                    }
                } else {
                    self.heal(i, j, amt, false);
                }
                self.on_attack_heal(i, j, is_skill, amt, index == 0);
                if let Some(heal_attack) = at {
                    self.gain_skill_points(
                        j,
                        heal_attack.heal_hit_sp,
                        SpSource::Talent,
                        SpGainOptions::default(),
                    );
                }
            } else if let Some(speed) = profile.projectile.speed().filter(|_| {
                profile.ranged && (self.actors[j].is_enemy() || self.is_registered_ally_target(j))
            }) {
                if profile.projectile == Projectile::Boomerang {
                    self.throw_boomerang(
                        i,
                        j,
                        speed,
                        FlyingAttack {
                            kind,
                            scale,
                            hits,
                            impact,
                        },
                    );
                } else {
                    self.launch(i, j, speed, scale, kind, hits, impact);
                }
            } else {
                self.strike(i, j, kind, scale, hits, impact);
            }
        }
        self.on_attack(i, &targets, is_skill, None);
        if let Some(k) = &c.skill {
            if self.actors[i].active {
                self.on_skill_attack_performed(i, &targets);
                if self.actors[i].active && k.kind == SkillKind::Ammo {
                    let mut count = usize::from(!no_ammo && !profile.preserve_ammo);
                    self.on_skill_ammo_cost(i, &mut count);
                    for _ in 0..count {
                        if !self.actors[i].active {
                            break;
                        }
                        if self.spend_skill_ammo(i, 1, Some(k)) && self.actors[i].active {
                            self.end_skill(i);
                        }
                    }
                } else if k.attack.enabled
                    && matches!(k.kind, SkillKind::Instant | SkillKind::Charges)
                {
                    if is_skill {
                        self.end_skill(i);
                    } else if k.sp_type == SpType::Attack {
                        self.gain_skill_points(i, 1., SpSource::Attack, SpGainOptions::default());
                    }
                }
            } else if k.sp_type == SpType::Attack {
                self.gain_skill_points(i, 1., SpSource::Attack, SpGainOptions::default());
            }
        }
        true
    }
    pub(in crate::engine) fn apply_attack_shield(&mut self, i: usize) {
        let Some(seat) = self.actors[i].field_owner else {
            return;
        };
        let player = &self.field.players[seat];
        let local = i - player.roster_start;
        let effects = player.effects(&self.effects);
        for s in effects.seat_hooks::<AttackShield>() {
            if let Some(key) = s.on_attack(local, self.actors[i].alive, &mut self.rng) {
                if !self.actors[i]
                    .buffs
                    .iter()
                    .any(|b| b.key == key && b.shield > 0)
                {
                    let mut b = Buff::new(key, Value::Null);
                    b.shield = 1;
                    self.actors[i].put(b);
                }
            }
        }
    }
    /// The unit a straight enemy projectile meets at (x, y): an ally unit on the map (not a device), not target-free
    /// (untargetable, invulnerable, asleep), camouflage allowed, within the selector radius, not hit yet by this
    /// projectile; the nearest first (one per check).
    fn sweep_target(&self, sweep: &Sweep, x: f64, y: f64) -> Option<usize> {
        (0..self.actors.len())
            .filter(|&j| {
                let a = &self.actors[j];
                a.enemy.is_none()
                    && a.alive
                    && !a.hidden
                    && !a.device
                    && !a.flag(Flag::Untargetable)
                    && !a.flag(Flag::Invulnerable)
                    && !a.flag(Flag::Sleep)
                    && !a.flag(Flag::Stealth)
                    && !sweep.hit.contains(&j)
                    && a.body_near(x, y, sweep.radius)
            })
            .min_by(|&j, &k| {
                let d = |i: usize| (self.actors[i].x - x).powi(2) + (self.actors[i].y - y).powi(2);
                d(j).total_cmp(&d(k)).then(j.cmp(&k))
            })
    }
    pub(super) fn flights(&mut self) {
        let mut landed = vec![];
        let mut keep = vec![];
        for mut p in std::mem::take(&mut self.shots) {
            if let Some(j) = p.target {
                let t = &self.actors[j];
                if t.alive && !t.hidden && t.seq == p.seq {
                    (p.tx, p.ty) = t.position();
                } else if p.hit_dead {
                    p.target = None;
                } else {
                    continue;
                }
            }
            let time_scale = if p.base_speed > 0. {
                p.speed / p.base_speed
            } else {
                1.
            };
            p.age += DT * time_scale;
            let (dx, dy) = (p.tx - p.x, p.ty - p.y);
            let d = hypot(dx, dy);
            let step = p.speed * DT;
            let expired = p.age >= p.max_age - 1e-9;
            // A straight projectile ends where it is when its life is over (it has no target to snap to); the others
            // keep the existing land-on-expiry rule.
            let lands = d <= step || (expired && p.sweep.is_none());
            if lands {
                (p.x, p.y) = (p.tx, p.ty);
            } else {
                p.x += (dx / d) * step;
                p.y += (dy / d) * step;
            }
            let mut flight = p.view();
            let mut cancel = false;
            self.on_projectile_step(&mut flight, &mut cancel);
            if let Some(progress) = &p.return_progress {
                let point = (flight.x, flight.y);
                progress
                    .0
                    .set((point, point == (flight.target_x, flight.target_y)));
            }
            if cancel {
                continue;
            }
            (p.x, p.y, p.tx, p.ty) = (flight.x, flight.y, flight.target_x, flight.target_y);
            p.speed = flight.speed;
            p.max_age = flight.max_age;
            p.hit_dead = flight.hit_dead;
            p.target = flight.target;
            p.seq = flight.target_deployment;
            p.source = flight.source;
            p.removable = flight.removable;
            if let Some(sweep) = p.sweep.as_mut()
                && let Some(j) = self.sweep_target(sweep, p.x, p.y)
            {
                sweep.hit.push(j);
                let meet = Rc::clone(&sweep.on_meet);
                if meet(self, j, p.x, p.y) {
                    continue;
                }
            }
            if expired && p.sweep.is_some() && !lands {
                continue;
            }
            if lands {
                landed.push(p);
            } else {
                keep.push(p);
            }
        }
        keep.append(&mut self.shots);
        self.shots = keep;
        for p in landed {
            let target = p
                .target
                .filter(|&j| self.actors[j].alive && self.actors[j].seq == p.seq);
            match p.impact {
                ShotImpact::Skill { on_hit, .. } => on_hit(self, target, p.x, p.y),
                ShotImpact::Attack { damage, .. } => damage.hit(self, p.a, target, (p.x, p.y)),
            }
        }
    }
}
