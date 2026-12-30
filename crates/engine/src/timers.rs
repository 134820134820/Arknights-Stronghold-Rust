use super::*;

#[derive(Debug)]
pub(super) enum Action {
    /// One unit's half-second aura pulse. Registered per carrier
    /// before the battle starts: among timers due at the same instant these run first, in unit order; a
    /// timer due earlier in the same tick runs before them.
    Break {
        device: usize,
        enemy: usize,
    },
    Recovery(area::HealingTimer),
    Wave {
        timer: Box<dyn WaveTimer>,
        holds_battle: bool,
        periodic_owner: Option<usize>,
    },
    Bleed {
        source: usize,
        target: usize,
        deployment: u32,
        amount: f64,
        left: u8,
    },
    Talent {
        unit: usize,
        deployment: u32,
        key: String,
        modifiers: Mods,
    },
}

#[derive(Debug)]
pub(super) struct Timer {
    due: f64,
    seq: u64,
    action: Action,
}

impl Battle {
    pub(super) fn schedule_auras(&mut self) {
        for i in 0..self.n_ops {
            // Each operator's kit and timers are installed completely before the next operator's.
            self.install_talent_auras(i);
            self.install_unit(i);
            self.install_actor_hooks(i);
        }
    }
    pub(super) fn schedule(&mut self, delay: f64, action: Action) -> u64 {
        self.timer_seq += 1;
        let due = self.time() + delay;
        self.next_timer = self.next_timer.min(due);
        self.timers.push(Timer {
            due,
            seq: self.timer_seq,
            action,
        });
        self.timer_seq
    }

    /// The pending heal-over-time timers.
    pub(super) fn recovery_timers_mut(&mut self) -> impl Iterator<Item = &mut area::HealingTimer> {
        self.timers.iter_mut().filter_map(|t| match &mut t.action {
            Action::Recovery(h) => Some(h),
            _ => None,
        })
    }

    pub(super) fn remove_actor_handlers(&mut self, owner: usize) {
        self.hooks.remove_owner(owner);
        self.timers.retain(|timer| {
            !matches!(
                timer.action,
                Action::Wave { periodic_owner: Some(unit), .. }
                    if unit == owner
            )
        });
    }

    pub(super) fn run_timers(&mut self) {
        let now = self.time() + 1e-9;

        // Cancellation can leave a conservative, early wake-up. Do not
        // retire other owners until at least one timer is genuinely due.
        if self.next_timer > now {
            return;
        }
        if !self.timers.iter().any(|t| t.due <= now) {
            self.next_timer = self
                .timers
                .iter()
                .map(|t| t.due)
                .fold(f64::INFINITY, f64::min);
            return;
        }
        let actors = &self.actors;
        // Retire recurring enemy timers at the end of the frame in which the enemy leaves.
        self.timers.retain(|t| {
            !matches!(
                t.action,
                Action::Wave { periodic_owner: Some(i), .. }
                    if actors[i].is_enemy() && !actors[i].alive
            )
        });
        let mut due = std::mem::take(&mut self.due_timers);
        self.next_timer = f64::INFINITY;
        due.extend(self.timers.extract_if(.., |t| {
            if t.due <= now {
                true
            } else {
                self.next_timer = self.next_timer.min(t.due);
                false
            }
        }));
        due.sort_by(|a: &Timer, b| a.due.total_cmp(&b.due).then(a.seq.cmp(&b.seq)));
        // A callback registered while draining the snapshot is first eligible next tick.
        for mut timer in due.drain(..) {
            for turn in 0..8 {
                let interval = match &mut timer.action {
                    Action::Break { device, enemy } => {
                        if self.actors[*device].alive
                            && self.actors[*enemy].alive
                            && self.actors[*enemy].blocker == Some(*device)
                        {
                            self.kill(*device, None);
                        }
                        None
                    }
                    Action::Recovery(timer) => self.recovery_pulse(timer),
                    Action::Wave { timer, .. } => timer.fire(self),
                    Action::Talent {
                        unit,
                        deployment,
                        key,
                        modifiers,
                    } => {
                        let a = &mut self.actors[*unit];
                        if a.alive && a.seq == *deployment {
                            let mut b = Buff::new(key, mods(modifiers));
                            b.source = Some(*unit);
                            a.put(b);
                        }
                        None
                    }
                    Action::Bleed {
                        source,
                        target,
                        deployment,
                        amount,
                        left,
                    } => {
                        if !self.actors[*target].alive
                            || self.actors[*target].seq != *deployment
                            || !self.actors[*source].alive
                        {
                            None
                        } else {
                            self.deferred_bleed_tick(*source, *target, *amount);
                            *left -= 1;
                            (*left > 0).then_some(1.)
                        }
                    }
                };
                let Some(interval) = interval else { break };
                timer.due += interval;
                if timer.due > now || turn == 7 {
                    if timer.due <= now {
                        timer.due = self.time() + interval;
                    }
                    self.next_timer = self.next_timer.min(timer.due);
                    self.timers.push(timer);
                    break;
                }
            }
        }
        self.due_timers = due;
    }
}

impl Timer {
    pub(super) fn holds_battle(&self) -> bool {
        matches!(
            self.action,
            Action::Wave {
                holds_battle: true,
                ..
            }
        )
    }
}

#[derive(Debug, Default)]
pub struct HitMemory(Vec<(usize, u32, f64)>);

impl HitMemory {
    /// Remember each deployment hit for `keep` seconds, including time outside the area.
    pub fn hit(&mut self, b: &Battle, targets: &mut Vec<usize>, keep: f64) {
        let now = b.time();
        self.0.retain(|&(_, _, until)| until > now + 1e-9);
        targets.retain(|&j| {
            let seq = b.actors[j].seq;
            if self.0.iter().any(|&(k, s, _)| (j, seq) == (k, s)) {
                return false;
            }
            self.0.push((j, seq, now + keep));
            true
        });
    }
}
