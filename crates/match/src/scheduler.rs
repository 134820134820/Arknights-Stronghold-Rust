use std::cmp::Ordering;
use std::collections::BinaryHeap;

pub const DEFAULT_START: f64 = 1_700_000_000_000.;
pub const DEFAULT_MAX_STEPS: usize = 10_000_000;
const MAX_DELAY: f64 = i32::MAX as f64;

fn clamp_delay(ms: f64) -> f64 {
    if ms.is_finite() {
        ms.clamp(0., MAX_DELAY)
    } else {
        0.
    }
}

pub type TimerId = u64;

#[derive(Clone)]
struct Entry<E> {
    id: TimerId,
    at: f64,
    seq: u64,
    every: f64,
    event: E,
}
impl<E> Ord for Entry<E> {
    fn cmp(&self, other: &Self) -> Ordering {
        other.at.total_cmp(&self.at).then(other.seq.cmp(&self.seq))
    }
}
impl<E> PartialOrd for Entry<E> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl<E> PartialEq for Entry<E> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl<E> Eq for Entry<E> {}

/// Each match owns the clock and event payloads. The phase machine dispatches a popped event.
#[derive(Clone)]
pub struct VirtualScheduler<E> {
    now: f64,
    seq: u64,
    queue: BinaryHeap<Entry<E>>,
    pub instant: bool,
    pub disposed: bool,
    pub executed: usize,
}

impl<E: Clone> VirtualScheduler<E> {
    pub fn new(start: f64, instant: bool) -> Self {
        Self {
            now: if start.is_nan() { 0. } else { start },
            seq: 0,
            queue: BinaryHeap::new(),
            instant,
            disposed: false,
            executed: 0,
        }
    }
    pub fn now(&self) -> f64 {
        self.now
    }
    fn push(&mut self, event: E, ms: f64, every: f64) -> Option<TimerId> {
        if self.disposed {
            return None;
        }
        self.seq += 1;
        let id = self.seq;
        self.queue.push(Entry {
            id,
            at: self.now + clamp_delay(ms),
            seq: id,
            every,
            event,
        });
        Some(id)
    }
    pub fn set_timeout(&mut self, event: E, ms: f64) -> Option<TimerId> {
        self.push(event, ms, 0.)
    }
    pub fn clear_timeout(&mut self, id: TimerId) {
        self.queue.retain(|entry| entry.id != id);
    }
    pub fn set_interval(&mut self, event: E, ms: f64) -> Option<TimerId> {
        let every = clamp_delay(ms).max(1.);
        self.push(event, every, every)
    }
    pub fn clear_interval(&mut self, id: TimerId) {
        self.clear_timeout(id);
    }
    pub fn pending(&self) -> usize {
        self.queue.len()
    }
    pub fn next_at(&self) -> Option<f64> {
        self.queue.peek().map(|entry| entry.at)
    }
    pub fn run_next(&mut self) -> Option<E> {
        let mut entry = self.queue.pop()?;
        self.now = self.now.max(entry.at);
        self.executed += 1;
        let event = entry.event.clone();
        if entry.every > 0. {
            // Rearm before dispatch so an interval can cancel itself.
            self.seq += 1;
            entry.at = self.now + entry.every;
            entry.seq = self.seq;
            self.queue.push(entry);
        }
        Some(event)
    }
    pub fn advance(&mut self, ms: f64, mut dispatch: impl FnMut(&mut Self, E)) {
        let target = self.now + ms.max(0.);
        while self.next_at().is_some_and(|at| at <= target) {
            let event = self.run_next().unwrap();
            dispatch(self, event);
        }
        self.now = self.now.max(target);
    }
    pub fn run_until(
        &mut self,
        mut pred: impl FnMut(&Self) -> bool,
        max_steps: usize,
        max_time: f64,
        mut dispatch: impl FnMut(&mut Self, E),
    ) -> bool {
        let limit = self.now + max_time;
        for _ in 0..max_steps {
            if pred(self) {
                return true;
            }
            if self.next_at().is_none_or(|at| at > limit) {
                break;
            }
            let event = self.run_next().unwrap();
            dispatch(self, event);
        }
        pred(self)
    }
    pub fn run_all(&mut self, max_steps: usize, mut dispatch: impl FnMut(&mut Self, E)) -> usize {
        let mut n = 0;
        while n < max_steps {
            let Some(event) = self.run_next() else { break };
            dispatch(self, event);
            n += 1;
        }
        n
    }
    pub fn dispose(&mut self) {
        self.disposed = true;
        self.queue.clear();
    }
}

impl<E: Clone> Default for VirtualScheduler<E> {
    fn default() -> Self {
        Self::new(DEFAULT_START, true)
    }
}
