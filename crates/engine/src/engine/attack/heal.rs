use super::super::*;

/// Heal options visible to event listeners. An explicitly tagged
/// self heal is different from a normal heal whose target happens to be its source.
#[derive(Clone, Copy, Debug)]
pub struct HealOptions {
    pub regen: bool,
    pub self_heal: bool,
    pub ignore_heal_free: bool,
    pub tags: Option<&'static [&'static str]>,
}
impl HealOptions {
    pub const SELF: Self = Self {
        regen: false,
        self_heal: true,
        ignore_heal_free: false,
        tags: None,
    };
}

impl Battle {
    pub fn heal_with_options(
        &mut self,
        source: impl Into<Option<usize>>,
        j: usize,
        amt: f64,
        options: HealOptions,
    ) -> f64 {
        let source = source.into();
        let HealOptions {
            regen,
            self_heal,
            ignore_heal_free,
            ..
        } = options;
        let target = &self.actors[j];
        let through = || source.is_some_and(|i| target.heals_through(i));
        if !target.alive
            || (source != Some(j)
                && !self_heal
                && ((target.flag(Flag::NoHeal) && !through())
                    || target.op.as_ref().is_some_and(|c| c.profile.no_heal)))
            || (!regen && !ignore_heal_free && target.flag(Flag::HealFree) && !through())
        {
            return 0.0;
        }
        let mut x = if regen {
            amt
        } else {
            let dealt = source.map_or(1., |i| self.actors[i].mul(Attr::HealingDealtMul));
            amt * dealt * self.actors[j].mul(Attr::HealingTakenMul)
        };
        if x <= 0.0 || !x.is_finite() {
            return 0.0;
        }
        let mut observed = x;
        self.on_heal(source, j, &mut observed, options);
        if !regen {
            x = if observed.is_finite() {
                observed.max(0.0)
            } else {
                0.0
            };
        }
        let t = &mut self.actors[j];
        if !t.alive {
            return 0.0;
        }
        let mut delta = x;
        self.on_hp_delta(j, &mut delta);
        let actual = self.restore_hp(source, j, delta);
        self.notify_heal_modifier(source, j, x, actual, options);
        actual
    }

    fn restore_hp(&mut self, source: Option<usize>, j: usize, delta: f64) -> f64 {
        let t = &mut self.actors[j];
        let actual = delta.min(t.s.hp - t.hp.get()).max(0.);
        t.put_hp(t.s.hp.min(t.hp.get() + actual));
        if let Some(i) = source {
            self.actors[i].healed += actual;
            if self.actors[i].op.is_some() || self.actors[i].token.is_some() {
                self.heal += actual;
            }
        }
        actual
    }

    pub(in crate::engine) fn recover_hp(&mut self, i: usize, dt: f64) {
        self.actors[i].regen_elapsed += dt;
        loop {
            let a = &mut self.actors[i];
            let period = a.s.regen.recip();
            let elapsed = a.regen_elapsed + TIMER_EPS;
            if elapsed <= period {
                break;
            }
            let observed = self.hooks.on_heal.observes(a) || self.hooks.on_hp_delta.observes(a);
            let actual = if observed {
                a.regen_elapsed -= period;
                self.heal(i, i, 1., true)
            } else {
                let points = (elapsed / period).ceil() - 1.;
                a.regen_elapsed -= points * period;
                self.restore_hp(Some(i), i, points)
            };
            let a = &self.actors[i];
            if self.field.players.len() > 1
                && !a.is_enemy()
                && let Some(slot) = a.field_owner
            {
                self.field.players[slot].settlement.heal += actual;
            }
            if !observed || !a.alive || a.s.regen <= 0. {
                break;
            }
        }
    }

    pub(in crate::engine) fn scale_skill_heal(
        &mut self,
        source: Option<usize>,
        j: usize,
        x: &mut f64,
        opts: HealOptions,
    ) {
        let Some(i) = source else { return };
        let a = &self.actors[i];
        let t = &self.actors[j];
        if !opts.regen && !opts.self_heal && a.active {
            if let Some(c) = &a.op {
                for talent in &c.talents {
                    *x *= talent.outgoing_heal(true, true, t.hp.get() / t.s.hp);
                }
            }
        }
    }
    pub(in crate::engine) fn pour_heal_barrier(
        &mut self,
        _: Option<usize>,
        j: usize,
        x: &mut f64,
        opts: HealOptions,
    ) {
        let now = self.time();
        let t = &mut self.actors[j];
        if !opts.regen && t.alive && t.active && *x > 0.0 {
            if let Some(h) =
                t.op.as_ref()
                    .and_then(|c| c.skill.as_ref())
                    .and_then(|k| k.attack.self_heal_barrier.as_ref())
            {
                let overflow = *x - (t.s.hp - t.hp.get()).max(0.0);
                if overflow > 0.0 {
                    let key = h.key();
                    let cap = t.s.hp * h.cap_ratio;
                    if let Some(old) = t.fields.buffs.iter_mut().find(|b| b.key == key) {
                        old.set_absorption((old.absorption() + overflow).min(cap));
                    } else {
                        let mut buff = Buff::new(key, Value::Null);
                        buff.injury.priority = -1000;
                        buff.set_absorption(overflow.min(cap));
                        if h.decay_per_second > 0. {
                            let until_next = 1. - (now - t.deployed_at).rem_euclid(1.);
                            buff.ticker = Some(Cadence::new(1., First::After(until_next))
                                .ticker(h.decay_per_second, Self::decay_heal_barrier));
                        }
                        t.put(buff);
                    }
                }
            }
        }
    }
    fn decay_heal_barrier(&mut self, i: usize, buff: &Buff) {
        let actor = &mut self.actors[i];
        if actor.active {
            return;
        }
        let Some(held) = actor
            .fields
            .buffs
            .iter_mut()
            .find(|held| held.seq == buff.seq)
        else {
            return;
        };
        let next = held.absorption() - buff.ticker.map_or(0., |ticker| ticker.data);
        if next > 1e-6 {
            held.set_absorption(next);
        } else {
            actor.remove_by_seq(buff.seq);
        }
    }

    fn notify_heal_modifier(
        &mut self,
        source: Option<usize>,
        target: usize,
        amount: f64,
        restored: f64,
        options: HealOptions,
    ) {
        if !options.regen && amount > 0. {
            self.on_modifier_applied(
                source,
                source,
                target,
                amount,
                &hooks::AppliedModifier::Heal {
                    options,
                    hp_restored: restored,
                },
            );
        }
    }
}
