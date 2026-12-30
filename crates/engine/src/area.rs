use super::*;
use crate::math::powi;
use simcore_model::projectile_flight::AftershockTiming;
use simcore_model::unit_content::Aftershocks;

const CONTINUES_HEAL: Cadence = Cadence::delayed(1.);

#[derive(Debug)]
pub(super) struct HealingTimer {
    source: usize,
    /// The source's deployment when it applied the heal over time.
    deployment: u32,
    /// Each recipient (with its deployment) and the time its buff runs out.
    targets: Vec<(usize, u32, f64)>,
    /// Healing per pulse, fixed from the source's ATK when the heal-over-time was applied.
    amount: f64,
}

impl Battle {
    pub(super) fn splash(
        &mut self,
        i: usize,
        main: Option<usize>,
        (x, y): (f64, f64),
        impact: UnitImpact,
        kind: DamageType,
        amount: f64,
    ) {
        let r = impact.splash;
        let amount = amount * self.actors[i].op.as_ref().unwrap().profile.splash_scale;
        let shot = Landing { point: (x, y), impact };
        let mut pass = FramePass::new(self.n_ops, self.actors.len());
        while let Some(j) = pass.next(&self.frame_order) {
            let a = &self.actors[j];
            if Some(j) == main
                || !a.is_exposed_enemy()
                || (a.stealthed() && !impact.splash_hits_invisible)
                || (a.is_flying() && !impact.splash_hits_fly)
            {
                continue;
            }
            if a.overlaps_circle(x, y, r) {
                let attack_type = if self.actors[i].op.as_ref().unwrap().profile.splash_dynamic {
                    AttackType::Splash
                } else {
                    AttackType::Normal
                };
                let mut dmg = impact.attack().bind(shot.hit(self, kind, amount, impact.path.into(), attack_type));
                dmg.off_target = true;
                dmg.tags.push("splash");
                self.deal_damage(j, dmg);
                if shot.source(self).is_some() {
                    self.on_splash_attack_hit(i, j, impact);
                }
            }
        }
    }
    pub(super) fn shock_gap(&self, i: usize) -> u32 {
        match self.actors[i].op.as_ref().and_then(|c| c.profile.aftershocks).map(|s| s.timing) {
            Some(AftershockTiming::Apart(delta)) => self.shot_gap(i, delta),
            _ => 0,
        }
    }

    pub(super) fn schedule_aftershocks(&mut self, i: usize, (x, y): (f64, f64), impact: UnitImpact) {
        let Some(profile) = self.actors[i].op.as_ref().map(|op| &op.profile) else {
            return;
        };
        let Some(Aftershocks { count, scale, timing }) = profile.aftershocks else {
            return;
        };
        let shot = Landing { point: (x, y), impact };
        let radius = profile.splash_radius;
        let r = if radius > 0. { radius } else { 1. };
        for k in 1..=count {
            let delay = match timing {
                AftershockTiming::AtStop(stay) => stay,
                AftershockTiming::Apart(delta) => {
                    let gap = match impact.launch {
                        Some(l) if shot.source(self).is_none() => l.shock_gap,
                        _ => self.shot_gap(i, delta),
                    };
                    f64::from(gap) * self.dt() * k as f64
                }
            };
            self.after_effect(delay, false, move |b| {
                for j in b.foes_overlapping_circle((x, y), r) {
                    if b.actors[j].is_flying() {
                        continue;
                    }
                    let mut dmg = shot.damage(b, DamageType::Phys, scale, DamagePath::Ranged, AttackType::Normal);
                    dmg.is_skill = false;
                    dmg.off_target = true;
                    dmg.tags.push("aftershock");
                    b.deal_damage(j, dmg);
                }
            });
        }
    }
    /// Frames between two shots of the attack unit `i` makes now, `delta` seconds at its clip's playback scale.
    fn shot_gap(&self, i: usize, delta: f64) -> u32 {
        let frame = self.frame();
        let a = &self.actors[i];
        match self.attack_state(i).and_then(|(_, record)| record) {
            Some(t) => t.delta_ticks(frame, delta, a.interval(), a.slow_down()),
            // An ability without a clip keeps its playback scale at 1.
            None => self.frame().wait(delta as f32),
        }
    }
    pub(super) fn chain_damage(
        &mut self,
        i: usize,
        j: usize,
        kind: DamageType,
        amount: f64,
        c: Chain,
        cast: AttackCast,
    ) {
        let aim = self.base_aim(i);
        let mut visited = vec![j];
        let mut prev = j;
        for k in 1..c.count {
            let mut best = None;
            let mut distance = f64::INFINITY;
            for (t, a) in self.field_foes() {
                if visited.contains(&t) || !self.can_target_enemy(t, aim) {
                    continue;
                }
                let (dx, dy) = (a.x - self.actors[prev].x, a.y - self.actors[prev].y);
                let d = hypot(dx, dy);
                if a.overlaps_circle(self.actors[prev].x, self.actors[prev].y, 1.7)
                    && d < distance - 1e-9
                {
                    best = Some(t);
                    distance = d;
                }
            }
            let Some(t) = best else { break };
            self.attack_damage_with_skill(
                cast,
                t,
                kind,
                amount * powi(1. - c.falloff, k as i32),
                AttackPath::Melee,
                false,
            );
            if c.sluggish > 0. {
                self.status(i, t, Status::Sluggish, c.sluggish);
            }
            visited.push(t);
            prev = t;
        }
        if c.sluggish > 0. {
            self.status(i, j, Status::Sluggish, c.sluggish);
        }
    }
    /// Next link of a healing chain: an unvisited ally within the 3×3 around the previous link.
    /// Targets at full health are allowed.
    pub fn next_heal(&self, i: usize, from: usize, seen: &[usize]) -> Option<usize> {
        let p = self.actors[from].tile();
        let mut best: Option<usize> = None;
        for (j, a) in self.deployed_units() {
            let q = a.tile();
            if seen.contains(&j) || a.hidden || (p.0 - q.0).abs() > 1 || (p.1 - q.1).abs() > 1 {
                continue;
            }
            if j != i
                && (a.flag(Flag::Isolated)
                    || (a.flag(Flag::NoHeal) && !a.heals_through(i))
                    || a.op.as_ref().is_some_and(|c| c.profile.no_heal))
            {
                continue;
            }
            if best.is_none_or(|k| {
                self.heal_order(HealFilter::HpRatioNewestFirst, j, k)
                    .is_lt()
            }) {
                best = Some(j);
            }
        }
        best
    }
    /// Healing scales accumulate along the chain. The free jump after the healer keeps the current scale.
    pub(super) fn heal_sequence(&mut self, i: usize, j: usize, base: f64, recovery: bool) -> Vec<usize> {
        let chain = self.actors[i]
            .op
            .as_ref()
            .and_then(|c| c.profile.heal_chain);
        let Some((count, falloff, self_scale)) = chain else {
            self.heal(i, j, base, false);
            return vec![j];
        };
        let skill = self.actors[i].op.as_ref().and_then(|c| c.skill.as_ref());
        let extra_hops = skill.and_then(|k| k.attack.heal_chain_extra_hops);
        let extra = skill.is_some_and(|k| k.attack.heal_chain_skip_self_falloff);
        let count = count + extra_hops.filter(|_| self.actors[i].active).unwrap_or(0);
        // All targets are selected before any heal lands or heal hook runs.
        // A free target does not consume a slot.
        let mut seen = vec![j];
        let mut prev = j;
        let mut used = usize::from(!(extra && j == i));
        while used < count {
            let Some(next) = self.next_heal(i, prev, &seen) else {
                break;
            };
            seen.push(next);
            used += usize::from(!(extra && next == i));
            prev = next;
        }

        let mut scale = 1.;
        for (n, &target) in seen.iter().enumerate() {
            if n > 0 && !(extra && seen[n - 1] == i) {
                scale *= 1. - falloff;
            }
            if target == i && !recovery {
                scale *= self_scale;
            }
            self.heal(i, target, base * scale, false);
        }
        seen
    }
    pub(super) fn lose_hp_share(&mut self, i: usize, ratio: f64) {
        let loss = self.actors[i].hp() * ratio;
        self.pay_nonlethal_hp_cost(i, loss);
    }
    pub(super) fn recovery_cast(&mut self, i: usize, dur: f64, scale: f64) {
        // Prefer the lowest HP ratio, then the nearest ally.
        let (x, y) = self.actors[i].position();
        let distance = |a: &Actor| (a.x - x).powi(2) + (a.y - y).powi(2);
        let target = self
            .deployed_units()
            .filter(|&(j, a)| {
                !a.hidden
                    && !a.device
                    && !a.heal_free_for(i)
                    && (j == i
                        || !(a.flag(Flag::Isolated)
                            || (a.flag(Flag::NoHeal) && !a.heals_through(i))
                            || a.op.as_ref().is_some_and(|c| c.profile.no_heal)))
                    && self.in_current_range(i, j)
            })
            .min_by(|(_, a), (_, b)| {
                a.hp_ratio()
                    .total_cmp(&b.hp_ratio())
                    .then_with(|| distance(a).total_cmp(&distance(b)))
                    .then(a.birth_order().cmp(&b.birth_order()))
            })
            .map(|(j, _)| j);
        if let Some(j) = target {
            self.ally_attack(i, vec![j], false, false, Some((dur, scale)));
        }
    }
    // Camouflage only while the recipient is not blocking, checked every 0.1 s. It switches on and off
    // without clearing camouflage from other sources.
    pub(super) fn recovery_camouflage(&mut self, i: usize, j: usize, duration: f64) {
        if let Some(at) = self.actors[j].buff_index("turdus:camouflage") {
            let running = &mut self.actors[j].fields.buffs[at];
            running.left = running.left.max(duration);
            return;
        }
        let mut buff = Buff::new("turdus:camouflage", Value::Null);
        buff.left = duration;
        buff.source = Some(i);
        buff.flags = json!({"camou": false});
        buff.ticker = Some(Cadence::delayed(0.1).ticker(0., |b, j, buff| {
            let enabled = !b.actors[j].is_blocking();
            if buff.flags["camou"] != enabled {
                let mut updated = buff.clone();
                updated.flags["camou"] = json!(enabled);
                b.actors[j].put(updated);
            }
        }));
        self.actors[j].put(buff);
    }

    /// A recovery cast's heal landed on HEALED: the heal over time starts.
    pub(super) fn recovery_over_time(
        &mut self,
        i: usize,
        healed: Vec<usize>,
        dur: f64,
        scale: f64,
    ) {
        if dur.round() > 0. && scale > 0. {
            // The healer's ATK is stored when the buff starts, so later ATK changes do not affect its pulses.
            let amount = self.actors[i].s.atk * scale;
            let deployment = self.actors[i].seq;
            // Reapplying from the same source only refills the remaining time of the buff already on the
            // recipient, keeping the larger of the new duration and the time left. The running heal keeps its
            // pulse timing and its stored ATK, and the buff lives on after its last pulse until that time runs
            // out.
            let now = self.time();
            let until = now + dur;
            let mut fresh = vec![];
            for j in healed {
                let seq = self.actors[j].seq;
                let running = self
                    .recovery_timers_mut()
                    .filter(|h| h.source == i && h.deployment == deployment)
                    .find_map(|h| {
                        h.targets
                            .iter_mut()
                            .find(|(k, s, end)| *k == j && *s == seq && *end >= now - 1e-6)
                    });
                match running {
                    Some((_, _, end)) => *end = end.max(until),
                    None => fresh.push((j, seq, until)),
                }
            }
            if !fresh.is_empty() {
                self.schedule(
                    CONTINUES_HEAL.delay(),
                    Action::Recovery(HealingTimer {
                        source: i,
                        deployment,
                        targets: fresh,
                        amount,
                    }),
                );
            }
        }
    }
    pub(super) fn recovery_pulse(&mut self, timer: &mut HealingTimer) -> Option<f64> {
        // The heal belongs to the recipient's current deployment: a redeployed unit does not inherit its
        // pulses. A pulse due at the moment the buff runs out still heals.
        let now = self.time();
        for &(j, seq, end) in &timer.targets {
            if end >= now - 1e-6 && self.actors[j].alive && self.actors[j].seq == seq {
                self.heal(timer.source, j, timer.amount, false);
            }
        }
        // a buff still running until its end can be refilled; the next pulse heals it if it lasts
        timer.targets.retain(|t| t.2 > now + 1e-6);
        (!timer.targets.is_empty()).then_some(CONTINUES_HEAL.interval)
    }
    /// Returns when the next stack is due.
    pub(super) fn tick_stacking_speed(&mut self) -> f64 {
        let dt = self.dt();
        let now = self.time() + self.dt();
        let mut next = hooks::ON_CHANGE;
        for &i in &self.roster.stacking_speed {
            let a = &mut self.actors[i];
            if !a.alive {
                continue;
            }
            let Some(c) = a.op.clone() else { continue };
            for t in &c.talents {
                if let Talent::TimedAttackSpeed {
                    interval,
                    first,
                    step,
                    cap,
                } = t
                {
                    if *interval <= 0. {
                        continue;
                    }
                    let clock = Cadence::new(*interval, *first);
                    let (stacks, due) = clock.count_and_next(now - a.deployed_at);
                    let count = stacks.min(*cap);
                    if count < *cap {
                        next = next.min(a.deployed_at + due - dt - 1e-9);
                    }
                    if count > 0 {
                        let aspd = count as f64 * step;
                        if !a
                            .buffs
                            .iter()
                            .any(|b| b.key == "halo:stack" && b.mods()["aspd"] == aspd)
                        {
                            a.put(Buff::new("halo:stack", json!({"aspd":aspd})));
                        }
                    }
                }
            }
        }
        next
    }
}
