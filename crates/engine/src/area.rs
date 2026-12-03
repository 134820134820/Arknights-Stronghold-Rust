use super::*;
use crate::math::powi;

#[derive(Debug)]
pub(super) struct HealingTimer {
    source: usize,
    targets: Vec<usize>,
    ticks: u32,
    scale: f64,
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
        for j in 0..self.actors.len() {
            let a = &self.actors[j];
            if Some(j) == main
                || !a.is_exposed_enemy()
                || a.stealthed()
                || (a.is_flying() && !impact.splash_hits_fly)
            {
                continue;
            }
            let (dx, dy) = (a.x - x, a.y - y);
            if dx * dx + dy * dy <= r * r + 1e-9 {
                let mut dmg = DamageEvent::new(Some(i), kind, amount);
                dmg.is_attack = true;
                dmg.is_skill = impact.is_skill();
                dmg.source_attack = impact.source_attack;
                dmg.attack_type = AttackType::Splash;
                dmg.path = Some(impact.path);
                dmg.tags.push("splash");
                self.deal_damage(j, dmg);
                self.on_splash_attack_hit(i, j, impact);
            }
        }
    }
    pub(super) fn schedule_aftershocks(&mut self, i: usize, (x, y): (f64, f64)) {
        let Some(profile) = self.actors[i].op.as_ref().map(|op| &op.profile) else {
            return;
        };
        let Some((count, scale)) = profile.aftershocks else {
            return;
        };
        for k in 1..=count {
            self.after_effect(0.3 * k as f64, false, move |b| {
                // Shock count is fixed at impact, but each delayed pulse reads the live profile radius.
                let radius = b.actors[i].op.as_ref().unwrap().profile.splash_radius;
                let r = if radius > 0. { radius } else { 1. };
                for j in b.centre_foes_in_radius((x, y), r) {
                    if b.actors[j].is_flying() {
                        continue;
                    }
                    let mut dmg =
                        DamageEvent::new(Some(i), DamageType::Phys, b.actors[i].s.atk * scale);
                    dmg.attack_type = AttackType::Splash;
                    dmg.tags.push("aftershock");
                    b.deal_damage(j, dmg);
                }
            });
        }
    }
    pub(super) fn chain_damage(
        &mut self,
        i: usize,
        j: usize,
        kind: DamageType,
        amount: f64,
        c: Chain,
        source_attack: Option<u32>,
    ) {
        let aim = self.base_aim(i);
        let mut visited = vec![j];
        let mut prev = j;
        for k in 1..c.count {
            let mut best = None;
            let mut distance = f64::INFINITY;
            for (t, a) in self.actors.iter().enumerate() {
                if visited.contains(&t) || !self.can_target_enemy(t, aim) {
                    continue;
                }
                let (dx, dy) = (a.x - self.actors[prev].x, a.y - self.actors[prev].y);
                let d = hypot(dx, dy);
                if a.body_near(self.actors[prev].x, self.actors[prev].y, 1.7) && d < distance - 1e-9
                {
                    best = Some(t);
                    distance = d;
                }
            }
            let Some(t) = best else { break };
            self.attack_damage_with_skill(
                i,
                t,
                kind,
                amount * powi(1. - c.falloff, k as i32),
                AttackPath::Melee,
                false,
                source_attack,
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
    pub fn next_heal(&self, i: usize, from: usize, seen: &[usize]) -> Option<usize> {
        let p = self.actors[from].tile();
        let mut best = None;
        let mut ratio = f64::INFINITY;
        let mut seq = 0;
        for (j, a) in self.actors.iter().enumerate() {
            let q = a.tile();
            if seen.contains(&j)
                || !a.alive
                || a.hidden
                || a.device
                || a.enemy.is_some()
                || (p.0 - q.0).abs() > 1
                || (p.1 - q.1).abs() > 1
            {
                continue;
            }
            if j != i
                && (a.flag(Flag::Isolated)
                    || (a.flag(Flag::NoHeal) && !a.heals_through(i))
                    || a.op.as_ref().is_some_and(|c| c.profile.no_heal))
            {
                continue;
            }
            let hp = a.hp.get() / a.s.hp;
            // Ties go to the later aggro order, which differs from deployment order for pieces fielded
            // at the start.
            if hp < ratio - 1e-12 || ((hp - ratio).abs() <= 1e-12 && a.aggro > seq) {
                ratio = hp;
                best = Some(j);
                seq = a.aggro;
            }
        }
        best
    }
    pub(super) fn heal_sequence(&mut self, i: usize, j: usize, base: f64) -> Vec<usize> {
        let chain = self.actors[i]
            .op
            .as_ref()
            .and_then(|c| c.profile.heal_chain);
        let self_scale = chain.map_or(1., |c| c.2);
        self.heal(i, j, base * if i == j { self_scale } else { 1. }, false);
        let mut seen = vec![j];
        let Some((count, falloff, _)) = chain else {
            return seen;
        };
        let skill = self.actors[i].op.as_ref().and_then(|c| c.skill.as_ref());
        let extra_hops = skill.and_then(|k| k.attack.heal_chain_extra_hops);
        let extra = skill.is_some_and(|k| k.attack.heal_chain_skip_self_falloff);
        let count = count + extra_hops.filter(|_| self.actors[i].active).unwrap_or(0);
        let mut prev = j;
        for k in 0..count {
            let mut amount = base * powi(1. - falloff, k as i32);
            if k > 0 {
                let Some(next) = self.next_heal(i, prev, &seen) else {
                    break;
                };
                prev = next;
                if prev == i {
                    amount *= self_scale;
                }
                self.heal(i, prev, amount, false);
                seen.push(prev);
            }
            if prev == i && extra {
                if let Some(next) = self.next_heal(i, prev, &seen) {
                    if k == 0 {
                        amount *= self_scale;
                    }
                    self.heal(i, next, amount, false);
                    seen.push(next);
                    prev = next;
                }
            }
        }
        seen
    }
    pub(super) fn recovery_cast(&mut self, i: usize, ratio: f64, dur: f64, scale: f64) {
        let loss = self.actors[i].hp() * ratio;
        self.lose_hp(i, loss, None, &[]);
        if !self.actors[i].alive {
            return;
        }
        let (targets, melee) = self.target_selection(i);
        let mut healed = Vec::new();
        if targets.is_empty()
            || !self.ally_attack(i, targets, melee, false, Some((dur, &mut healed)))
        {
            return;
        }
        let ticks = dur.round().max(0.) as u32;
        if ticks > 0 && scale > 0. {
            self.schedule(
                1.,
                Action::Recovery(HealingTimer {
                    source: i,
                    targets: healed,
                    ticks,
                    scale,
                }),
            );
        }
    }
    pub(super) fn recovery_pulse(&mut self, timer: &mut HealingTimer) -> Option<f64> {
        if !self.actors[timer.source].alive {
            return None;
        }
        let amt = self.actors[timer.source].s.atk * timer.scale;
        for &j in &timer.targets {
            self.heal(timer.source, j, amt, false);
        }
        timer.ticks -= 1;
        (timer.ticks > 0).then_some(1.)
    }
    pub(super) fn tick_stacking_speed(&mut self) {
        let now = self.time() + DT;
        for a in &mut self.actors[..self.n_ops] {
            if !a.alive {
                continue;
            }
            let Some(c) = a.op.clone() else { continue };
            for t in &c.talents {
                if let Talent::TimedAttackSpeed {
                    interval,
                    step,
                    cap,
                } = t
                {
                    if *interval <= 0. {
                        continue;
                    }
                    let count =
                        (((now - a.deployed_at + 1e-9) / interval).floor() as usize).min(*cap);
                    if count > 0 {
                        let aspd = count as f64 * step;
                        if !a
                            .buffs
                            .iter()
                            .any(|b| b.key == "halo:stack" && b.mods["aspd"] == aspd)
                        {
                            a.put(Buff::new("halo:stack", json!({"aspd":aspd})));
                        }
                    }
                }
            }
        }
    }
}
