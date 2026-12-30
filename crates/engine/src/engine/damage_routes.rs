use super::*;

type Applies = fn(&Battle, usize) -> bool;
type Owned = fn(&Battle, usize, usize) -> bool;

#[derive(Clone, Copy)]
enum Scope {
    Field,
    Source(usize),
    Target(usize),
    From(Applies),
    To(Applies),
    FixedFrom(fn(&Actor) -> bool),
    FixedTo(fn(&Actor) -> bool),
    EitherKit(fn(&Actor) -> bool),
    OwnedSource(usize, Owned),
    OwnedTarget(usize, Owned),
}

#[derive(Clone)]
struct Rule<F> {
    scope: Scope,
    run: F,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Mask {
    source: u64,
    target: u64,
    live: u64,
}

pub(super) struct Routes<F> {
    listeners: Event<Rule<F>>,
    pub(super) rows: Vec<Mask>,
    pub(super) words: usize,
}

impl<F> Default for Routes<F> {
    fn default() -> Self {
        Self {
            listeners: Event::default(),
            rows: Vec::new(),
            words: 0,
        }
    }
}

impl<F: Clone> Routes<F> {
    fn register(
        &mut self,
        scope: Scope,
        owner: Option<usize>,
        priority: i32,
        once: bool,
        run: F,
    ) -> Subscription {
        let handle = self
            .listeners
            .subscribe(owner, priority, once, Rule { scope, run });
        self.invalidate();
        handle
    }

    fn remove_owner(&mut self, owner: usize) {
        if self.listeners.0.iter().any(|l| l.owner == Some(owner)) {
            self.listeners.remove_owner(owner);
            self.invalidate();
        }
    }

    fn invalidate(&mut self) {
        self.rows.clear();
        self.words = self.listeners.0.len().div_ceil(64);
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        if self.words <= 1 {
            self.rows.len()
        } else {
            self.rows.len() / self.words
        }
    }

    pub(super) fn bind(&self, actor: &Actor, i: usize, word: usize) -> Mask {
        let mut row = Mask::default();
        for (k, listener) in self.listeners.0[word * 64..].iter().take(64).enumerate() {
            let bit = 1 << k;
            match listener.callback.scope {
                Scope::Field => row.target |= bit,
                Scope::Source(owner) if owner == i => row.source |= bit,
                Scope::Target(owner) if owner == i => row.target |= bit,
                Scope::FixedFrom(test) if test(actor) => row.source |= bit,
                Scope::FixedTo(test) if test(actor) => row.target |= bit,
                Scope::EitherKit(test) if test(actor) => {
                    row.source |= bit;
                    row.target |= bit;
                }
                Scope::From(_) | Scope::To(_) | Scope::OwnedSource(..) | Scope::OwnedTarget(..) => {
                    row.live |= bit;
                }
                _ => {}
            }
        }
        row
    }

    #[cold]
    pub(super) fn audit(
        &self,
        b: &Battle,
        stage: &str,
        source: Option<usize>,
        target: usize,
    ) -> Option<String> {
        for i in [source, Some(target)].into_iter().flatten() {
            for word in 0..self.words {
                let fresh = self.bind(&b.actors[i], i, word);
                let stored = self.rows[i * self.words + word];
                if stored != fresh {
                    let bits = (stored.source ^ fresh.source)
                        | (stored.target ^ fresh.target)
                        | (stored.live ^ fresh.live);
                    let rule = word * 64 + bits.trailing_zeros() as usize;
                    return Some(format!(
                        "stale damage route {stage} rule {rule} for actor {i} ({})", b.actors[i].key
                    ));
                }
            }
        }
        None
    }

    #[inline]
    fn mask(&self, b: &Battle, source: Option<usize>, target: usize, word: usize) -> u64 {
        let row = self.rows[target * self.words + word];
        let mut bits = row.target | source.map_or(0, |i| self.rows[i * self.words + word].source);
        let mut pending = row.live;
        while pending != 0 {
            let k = pending.trailing_zeros() as usize;
            pending &= pending - 1;
            let applies = match self.listeners.0[word * 64 + k].callback.scope {
                Scope::From(test) => source.is_some_and(|i| test(b, i)),
                Scope::To(test) => test(b, target),
                Scope::OwnedSource(owner, test) => source.is_some_and(|i| test(b, owner, i)),
                Scope::OwnedTarget(owner, test) => test(b, owner, target),
                _ => unreachable!(),
            };
            if applies {
                bits |= 1 << k;
            }
        }
        bits
    }

    #[inline]
    pub(super) fn select(
        &self,
        b: &Battle,
        source: Option<usize>,
        target: usize,
    ) -> Option<Selection<F>> {
        if self.words == 0 {
            return None;
        }
        if self.words != 1 {
            return self.select_pages(b, source, target);
        }
        let bits = self.mask(b, source, target, 0);
        if bits == 0 {
            return None;
        }
        Some(Selection {
            list: self.listeners.snapshot(),
            first: bits,
            more: Vec::new(),
        })
    }

    #[cold]
    fn select_pages(
        &self,
        b: &Battle,
        source: Option<usize>,
        target: usize,
    ) -> Option<Selection<F>> {
        let mut bits = (0..self.words)
            .map(|k| self.mask(b, source, target, k))
            .collect::<Vec<_>>();
        if bits.iter().all(|&word| word == 0) {
            return None;
        }
        let first = bits.remove(0);
        Some(Selection {
            list: self.listeners.snapshot(),
            first,
            more: bits,
        })
    }
}

pub(super) struct Selection<F> {
    list: Rc<Vec<Listener<Rule<F>>>>,
    first: u64,
    more: Vec<u64>,
}

impl<F> Selection<F> {
    #[inline(never)]
    pub(super) fn emit(
        &self,
        b: &mut Battle,
        stage: &'static str,
        mut run: impl FnMut(&mut Battle, &F),
    ) {
        let frame = b.hooks.depth;
        if frame == b.hooks.stopped.len() {
            b.fault.get_or_insert_with(|| format!("hook depth {stage}"));
            return;
        }
        b.hooks.stopped[frame] = false;
        b.hooks.depth += 1;
        let previous = b.hooks.owner;
        let mut bits = self.first;
        let mut page = 0;
        loop {
            if bits == 0 {
                let Some(&next) = self.more.get(page) else {
                    break;
                };
                bits = next;
                page += 1;
                continue;
            }
            let listener = &self.list[page * 64 + bits.trailing_zeros() as usize];
            bits &= bits - 1;
            if listener.handle.0.get() {
                continue;
            }
            b.hooks.idle = false;
            b.hooks.owner = listener.owner;
            run(b, &listener.callback.run);
            if listener.once {
                listener.handle.remove();
            }
            if b.hooks.stopped[frame] {
                break;
            }
        }
        b.hooks.owner = previous;
        b.hooks.depth -= 1;
    }
}

macro_rules! routed_event {
    ($name:ident($([$skip:ident: $source:ty],)? $($arg:ident: $ty:ty),*)) => {
        #[derive(Default)]
        pub struct $name(pub(super) Routes<Rc<dyn Fn(&mut Battle, $($source,)? $($ty),*)>>);

        impl $name {
            pub fn on(&mut self, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.0.register(Scope::Field, None, priority, once, Rc::new(run))
            }

            pub fn on_owned(&mut self, owner: usize, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.0.register(Scope::Field, Some(owner), priority, once, Rc::new(run))
            }

            pub fn from_unit(
                &mut self,
                unit: usize,
                priority: i32,
                once: bool,
                run: impl Fn(&mut Battle, usize, $($ty),*) + 'static,
            ) -> Subscription {
                self.0.register(Scope::Source(unit), Some(unit), priority, once,
                    Rc::new(move |b, $($skip,)? $($arg),*| run(b, unit, $($arg),*)))
            }

            pub fn to_unit(&mut self, unit: usize, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.0.register(Scope::Target(unit), Some(unit), priority, once, Rc::new(run))
            }

            pub fn from_actor(&mut self, test: Applies, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.0.register(Scope::From(test), None, priority, once, Rc::new(run))
            }

            pub fn to_actor(&mut self, test: Applies, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.0.register(Scope::To(test), None, priority, once, Rc::new(run))
            }

            pub(crate) fn on_source_definition(&mut self, test: fn(&Actor) -> bool, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.0.register(Scope::FixedFrom(test), None, priority, once, Rc::new(run))
            }

            pub(crate) fn on_target_definition(&mut self, test: fn(&Actor) -> bool, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.0.register(Scope::FixedTo(test), None, priority, once, Rc::new(run))
            }

            pub fn from_kit<T: 'static>(&mut self, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.on_source_definition(|a| a.unit_config::<T>().is_some(), priority, once, run)
            }

            pub fn to_kit<T: 'static>(&mut self, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.on_target_definition(|a| a.unit_config::<T>().is_some(), priority, once, run)
            }

            pub fn either_kit<T: 'static>(&mut self, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.0.register(Scope::EitherKit(|a| a.unit_config::<T>().is_some()), None, priority, once, Rc::new(run))
            }

            pub fn to_owned_targets(&mut self, owner: usize, test: Owned, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.0.register(Scope::OwnedTarget(owner, test), Some(owner), priority, once, Rc::new(run))
            }

            pub fn from_owned_sources(&mut self, owner: usize, test: Owned, priority: i32, once: bool, run: impl Fn(&mut Battle, $($source,)? $($ty),*) + 'static) -> Subscription {
                self.0.register(Scope::OwnedSource(owner, test), Some(owner), priority, once, Rc::new(run))
            }

            pub(super) fn remove_owner(&mut self, owner: usize) {
                self.0.remove_owner(owner);
            }
        }
    };
}

routed_event!(DamageHitEvent(target: usize, hit: &mut DamageEvent));
routed_event!(DamageCalculateEvent(target: usize, hit: &mut DamageEvent));
routed_event!(DamageOutputEvent(target: usize, hit: &mut DamageEvent, amount: &mut f64));
routed_event!(DamageTakenEvent(target: usize, hit: &DamageEvent, amount: f64));
routed_event!(DamageAppliedEvent(target: usize, hit: &DamageEvent, amount: f64, removed: f64));
routed_event!(DamageLandingEvent(target: usize, hit: &DamageEvent, amount: f64));
routed_event!(DamageBeforeApplyEvent(target: usize, hit: &mut DamageEvent, amount: &mut f64));
routed_event!(HpDamageEvent(target: usize, hit: &DamageEvent, settlement: &mut HpDamage));
routed_event!(HpRemovedEvent(target: usize, removed: f64));

routed_event!(AttackScaleEvent([_source: usize], amount: &mut f64));
routed_event!(ModifierAppliedEvent(
    [_source: Option<usize>], credit: Option<usize>, target: usize, amount: f64, modifier: &AppliedModifier<'_>
));
routed_event!(DamagedEvent(
    [_source: Option<usize>], target: usize, kind: DamageType, amount: f64, path: DamagePath, normal: bool
));
