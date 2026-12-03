use super::*;

#[derive(Debug)]
pub(super) enum Action {
    /// One unit's half-second pulse (area effects; a retry of its summoned piece). Registered per unit
    /// before the battle starts: among timers due at the same instant these run first, in unit order; a
    /// timer due earlier in the same tick runs before them.
    UnitPulse(usize),
    Break {
        device: usize,
        enemy: usize,
    },
    Spirit(unit_runtime::SpiritPulse),
    Recovery(area::HealingTimer),
    Wave {
        timer: Box<dyn WaveTimer>,
        holds_battle: bool,
        periodic_owner: Option<usize>,
    },
    Bleed {
        source: usize,
        target: usize,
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
            // JS installs a kit and its timers before moving on to the next operator.
            self.schedule(0., Action::UnitPulse(i));
            self.install_unit(i);
            self.install_actor_hooks(i);
        }
    }
    pub(super) fn schedule(&mut self, delay: f64, action: Action) -> u64 {
        self.timer_seq += 1;
        self.timers.push(Timer {
            due: self.time() + delay,
            seq: self.timer_seq,
            action,
        });
        self.timer_seq
    }

    pub(super) fn remove_actor_handlers(&mut self, owner: usize) {
        self.hooks.remove_owner(owner);
        self.timers.retain(|timer| {
            !matches!(
                timer.action,
                Action::UnitPulse(unit) | Action::Wave { periodic_owner: Some(unit), .. }
                    if unit == owner
            )
        });
    }

    pub(super) fn run_timers(&mut self) {
        let now = self.time() + 1e-9;

        if !self.timers.iter().any(|t| t.due <= now) {
            return;
        }
        let actors = &self.actors;
        self.timers.retain(|t| {
            !matches!(
                t.action,
                Action::Wave { periodic_owner: Some(i), .. }
                    if actors[i].is_enemy() && !actors[i].alive
            )
        });
        let mut due = std::mem::take(&mut self.due_timers);
        due.extend(self.timers.extract_if(.., |t| t.due <= now));
        due.sort_by(|a: &Timer, b| a.due.total_cmp(&b.due).then(a.seq.cmp(&b.seq)));
        // A callback registered while draining the snapshot is first eligible next tick.
        for mut timer in due.drain(..) {
            for turn in 0..8 {
                let interval = match &mut timer.action {
                    Action::UnitPulse(i) => {
                        let i = *i;
                        self.pulse_talent_auras(i);
                        Some(0.5)
                    }
                    Action::Break { device, enemy } => {
                        if self.actors[*device].alive
                            && self.actors[*enemy].alive
                            && self.actors[*enemy].blocker == Some(*device)
                        {
                            self.kill(*device, None);
                        }
                        None
                    }
                    Action::Spirit(pulse) => self.spirit_pulse(pulse),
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
                        amount,
                        left,
                    } => {
                        if !self.actors[*target].alive || !self.actors[*source].alive {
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
