use super::{Battle, Buff, ContactClocks};

pub use simcore_model::unit_content::First;

#[derive(Clone, Copy, Debug)]
/// Interval and first tick of a periodic effect, in battle seconds.
pub struct Cadence {
    pub(super) interval: f64,
    pub(super) first: First,
}

impl Cadence {
    pub const fn new(interval: f64, first: First) -> Self {
        Self { interval, first }
    }

    pub const fn delayed(interval: f64) -> Self {
        Self::new(interval, First::AfterInterval)
    }

    pub const fn immediate(interval: f64) -> Self {
        Self::new(interval, First::Immediate)
    }

    pub const fn each_frame() -> Self {
        Self::immediate(0.)
    }

    pub const fn dormant() -> Self {
        Self::delayed(f64::INFINITY)
    }

    pub(super) fn delay(self) -> f64 {
        match self.first {
            First::Immediate => 0.,
            First::AfterInterval => self.interval,
            First::After(seconds) => seconds,
        }
    }

    pub(super) fn count_and_next(self, elapsed: f64) -> (usize, f64) {
        let since = elapsed + 1e-9 - self.delay();
        let count = if since < 0. { 0 } else { 1 + (since / self.interval).floor() as usize };
        (count, self.delay() + count as f64 * self.interval)
    }

    pub fn starting(self, origin: f64) -> Schedule {
        Schedule {
            next: origin + self.delay(),
            interval: self.interval,
        }
    }

    pub fn aura_including_entry(self, dt: f64) -> Self {
        Self::new(self.interval, First::After((self.delay() - dt).max(0.)))
    }

    pub fn ticker(self, data: f64, tick: fn(&mut Battle, usize, &Buff)) -> BuffTicker {
        let acc = match self.first {
            First::Immediate => self.interval,
            First::AfterInterval => 0.,
            First::After(delay) => self.interval - delay,
        };
        BuffTicker {
            interval: self.interval,
            acc,
            data,
            tick,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BuffTicker {
    interval: f64,
    acc: f64,
    pub data: f64,
    tick: fn(&mut Battle, usize, &Buff),
}

impl BuffTicker {
    pub(super) fn inherit_phase(&mut self, old: &Self) {
        self.acc = old.acc;
    }

    pub(super) fn is_each_frame(&self) -> bool {
        self.interval == 0.
    }

    pub fn restart(&mut self, clock: Cadence) {
        *self = clock.ticker(self.data, self.tick);
    }

    pub(super) fn set_period(&mut self, seconds: f64) {
        self.interval = seconds;
    }

    pub fn elapsed(self) -> f64 {
        self.acc
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Schedule {
    next: f64,
    interval: f64,
}

impl Schedule {
    pub fn next_at(&self) -> f64 {
        self.next
    }

    pub fn due_before(&mut self, now: f64, end: f64) -> bool {
        self.next < end - 1e-9 && self.due(now)
    }

    pub fn due(&mut self, now: f64) -> bool {
        if now + 1e-9 < self.next {
            return false;
        }
        self.next += self.interval;
        true
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Beat(Option<f64>);

impl Beat {
    pub fn reset(&mut self) {
        self.0 = None;
    }

    pub fn advance(&mut self, dt: f64, clock: Cadence) -> bool {
        self.advance_many(dt, clock, 1) != 0
    }

    pub fn at_frame_start(&mut self, dt: f64, clock: Cadence) -> bool {
        let due = self.advance(0., clock);
        *self.0.as_mut().unwrap() -= dt;
        due
    }

    pub fn advance_many(&mut self, dt: f64, clock: Cadence, limit: usize) -> usize {
        let left = self.0.get_or_insert_with(|| clock.delay());
        *left -= dt;
        let mut count = 0;
        while count < limit && *left <= 1e-9 {
            *left += clock.interval;
            count += 1;
        }
        count
    }
}

#[derive(Clone, Copy, Debug)]
pub enum OnExit {
    Detach,
    IgnoreDuringHitLock(f64),
}

impl Battle {
    pub(super) fn run_buff_ticker(&mut self, i: usize, mut at: usize, dt: f64) -> Option<usize> {
        let seq = self.actors[i].buffs[at].seq;
        for call in 0..8 {
            let buff = &mut self.actors[i].fields.buffs[at];
            let Some(timer) = buff.ticker.as_mut() else { break };
            if !(timer.interval > 0.) {
                if call == 0 {
                    let (tick, snapshot) = (timer.tick, buff.clone());
                    tick(self, i, &snapshot);
                }
                break;
            }
            if call == 0 {
                timer.acc += dt;
            }
            if timer.acc < timer.interval - 1e-9 {
                break;
            }
            timer.acc -= timer.interval;
            let (tick, snapshot) = (timer.tick, buff.clone());
            tick(self, i, &snapshot);
            at = self.actors[i].buffs.iter().position(|b| b.seq == seq)?;
        }
        self.actors[i].buffs.get(at).filter(|b| b.seq == seq).map(|_| at)
    }

    pub(super) fn start_at_impact(&mut self, clock: Cadence, mut tick: impl FnMut(&mut Battle) -> bool + 'static) {
        if clock.delay() > 0. {
            self.schedule_periodic(clock, None, tick);
        } else if tick(self) {
            self.schedule_periodic(Cadence::delayed(clock.interval), None, tick);
        }
    }

    pub fn periodic_ground(
        &mut self,
        life: f64,
        cadence: Cadence,
        exit: OnExit,
        targets: impl Fn(&Battle) -> Vec<usize> + 'static,
        hit: impl Fn(&mut Battle, usize) + 'static,
    ) {
        if life <= 0. {
            return;
        }
        let end = self.time() + life;
        let mut clocks = ContactClocks::default();
        let mut records = std::collections::BTreeMap::<(usize, u32), (f64, bool)>::new();
        let mut sample = move |b: &mut Battle| {
            let now = b.time();
            let mut inside = targets(b);
            if let OnExit::IgnoreDuringHitLock(keep) = exit {
                records.retain(|&(i, generation), (until, was_inside)| {
                    let a = &b.actors()[i];
                    if !a.is_alive() || a.deployment() != generation {
                        return false;
                    }
                    if inside.contains(&i) {
                        if !*was_inside && now + 1e-9 >= *until {
                            *until = now + keep;
                        }
                        *was_inside = true;
                        return true;
                    }
                    if std::mem::take(was_inside) && now + 1e-9 >= *until {
                        return false;
                    }
                    inside.push(i);
                    true
                });
                for &i in &inside {
                    records
                        .entry((i, b.actors()[i].deployment()))
                        .or_insert((now + keep, true));
                }
            }
            for i in clocks.due(b, &inside, cadence) {
                hit(b, i);
            }
            now + 1e-9 < end
        };
        if sample(self) {
            self.schedule_periodic(Cadence::delayed(self.dt()), None, sample);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_interval_phase_pause_and_reset() {
        for fps in [20, 30] {
            for (first, expected) in [
                (First::Immediate, 7),
                (First::AfterInterval, 6),
                (First::After(0.5), 7),
            ] {
                let mut phase = Beat::default();
                let c = Cadence::new(1., first);
                let ticks = (0..13 * fps / 2)
                    .filter(|_| phase.advance(1. / fps as f64, c))
                    .count();
                assert_eq!(ticks, expected);
                phase.reset();
                assert_eq!(phase.advance(0., c), matches!(first, First::Immediate));
            }
            let mut phase = Beat::default();
            let c = Cadence::delayed(0.33);
            assert_eq!(
                (0..10 * fps)
                    .filter(|_| phase.advance(1. / fps as f64, c))
                    .count(),
                30
            );
        }
    }
}
