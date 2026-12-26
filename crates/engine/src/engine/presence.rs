//! What the auras and range indexes of a battle react to.
//!
//! An aura's targets follow from who stands where, who is up, shown, casting or blocked, and the buffs everyone holds.
//! Those facts are written only through the setters here (`Presence` can be read but not assigned), and each real change
//! moves the battle's `revision` on. `Battle::hold_aura_on` compares one number per frame and runs its refresh only when
//! something moved. What happens on the allied side is also counted by itself (`Watch::ALLIES`).
use super::*;

/// A `Battle::revision` a kit remembers. It does not compare: see `Battle::unmoved`.
#[derive(Clone, Copy, Debug)]
pub struct Revision(pub(super) u64);

/// Shared by a battle and all its actors.
#[derive(Debug, Default)]
pub struct Shared {
    /// The last buff identity given out.
    pub(super) last: Cell<u64>,
    /// An actor holds a fault for the battle to collect.
    pub(super) invalid: Cell<bool>,
    revision: Cell<u64>,
    allies: Cell<u64>,
    health: Cell<u64>,
    places: Cell<u64>,
    /// The enemy index of this frame is built: an enemy moved from here on is not in it.
    pub(super) indexed: Cell<bool>,
    /// See `Battle::audit`.
    pub(super) audited: Cell<bool>,
    /// How far the battle moves in one frame.
    pub(super) frame: Cell<Frame>,
}

impl Shared {
    #[inline]
    pub(super) fn revision(&self) -> u64 {
        self.revision.get()
    }

    /// Whether work may be skipped and what is remembered be used again. Every place that does either asks here, so that
    /// `Battle::audit` can refuse it.
    #[inline]
    pub(super) fn may_skip(&self) -> bool {
        !self.audited.get()
    }

    /// Whether what was worked out at revision `seen` may be used again, now at `current`.
    #[inline]
    pub(super) fn unmoved(&self, seen: u64, current: u64) -> bool {
        seen == current && self.may_skip()
    }

    /// Counts the changes to allies only.
    #[inline]
    pub(super) fn allies(&self) -> u64 {
        self.allies.get()
    }

    #[inline]
    pub(super) fn bump(&self, enemy: bool) {
        self.revision.set(self.revision.get() + 1);
        if !enemy {
            self.allies.set(self.allies.get() + 1);
        }
    }
}

/// What a frame-end listener reads, besides the clock. It sleeps while none of it changes (`TickEvent::when`).
///
/// Nothing here covers SP, stored charges, cooldowns, a wind-up under way, how much an element gauge holds, what a buff
/// has left, whom a unit is attacking, or what kits keep on units, seats and the battle. A listener that reads any of
/// those from elsewhere than its own notes runs every frame.
#[derive(Clone, Copy, PartialEq)]
pub struct Watch(u8);

impl Watch {
    /// The part of `ANYONE` that is about allies, summons and devices included, and not about enemies.
    pub const ALLIES: Self = Self(1);
    /// `Battle::revision`: units joining; `alive`, `hidden`, `active` and `blocker`; the entrance running out; the tile a
    /// unit is on and the tiles an enemy's body reaches; the attack range; buffs coming, going or changing what they give,
    /// and with them the stats and flags; an element gauge leaving zero or coming back to it.
    pub const ANYONE: Self = Self(2);
    /// Anyone's HP. Max HP is in `ANYONE`.
    pub const HEALTH: Self = Self(4);
    /// Anyone's exact position: while an enemy walks, every frame.
    pub const PLACES: Self = Self(8);

    #[inline]
    pub(super) const fn has(self, part: Self) -> bool {
        self.0 & part.0 != 0
    }

    /// A number that stays the same while nothing watched changes.
    #[inline]
    pub(super) fn count(self, shared: &Shared) -> u64 {
        let mut sum = 0;
        if self.has(Self::ANYONE) {
            sum += shared.revision.get();
        } else if self.has(Self::ALLIES) {
            sum += shared.allies.get();
        }
        if self.has(Self::HEALTH) {
            sum += shared.health.get();
        }
        if self.has(Self::PLACES) {
            sum += shared.places.get();
        }
        sum
    }
}

impl std::ops::BitOr for Watch {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Read through any `Actor`. Writing one here instead of through its setter would leave the auras asleep, so it does not
/// compile:
///
/// ```compile_fail,E0594
/// fn shove(b: &mut simcore_engine::engine::Battle) {
///     b.actor_mut(0).x = 3.;
/// }
/// ```
#[derive(Debug, Default)]
pub struct Presence {
    pub x: f64,
    pub y: f64,
    /// The tile `(x, y)` is on.
    pub tile: Tile,
    pub alive: bool,
    pub hidden: bool,
    pub active: bool,
    pub blocker: Option<usize>,
    pub enemy: bool,
    pub buff_seq: Rc<Shared>,
}

/// The only way to a `Presence` from outside this file is to read it.
#[derive(Debug, Default)]
pub struct Tracked(Presence);

impl std::ops::Deref for Tracked {
    type Target = Presence;

    #[inline]
    fn deref(&self) -> &Presence {
        &self.0
    }
}

macro_rules! setters {
    ($($set:ident $field:ident $ty:ty),*) => {
        $(#[inline]
        pub(super) fn $set(&mut self, value: $ty) {
            if self.0.$field != value {
                self.0.$field = value;
                self.0.buff_seq.bump(self.0.enemy);
            }
        })*
    };
}

impl Tracked {
    pub(super) fn at(x: f64, y: f64) -> Self {
        Self(Presence {
            x,
            y,
            tile: movement::position_tile((x, y)),
            ..Presence::default()
        })
    }

    pub(super) fn join(&mut self, shared: &Rc<Shared>, enemy: bool) {
        self.0.buff_seq = Rc::clone(shared);
        self.0.enemy = enemy;
        shared.bump(enemy);
    }

    setters!(set_alive alive bool, set_hidden hidden bool, set_active active bool, set_blocker blocker Option<usize>);
}

impl Actor {
    /// Stand at `(x, y)`. An ally counts as moved when its tile changes; the footprint of an enemy is compared when the
    /// index is built, so only one displaced after that counts at once.
    pub(super) fn place(&mut self, x: f64, y: f64) {
        let spot = &mut self.fields.presence.0;
        if (spot.x, spot.y) == (x, y) {
            return;
        }
        (spot.x, spot.y) = (x, y);
        spot.buff_seq.places.set(spot.buff_seq.places.get() + 1);
        let before = std::mem::replace(&mut spot.tile, movement::position_tile((x, y)));
        if self.tile() != before || self.is_enemy() && self.buff_seq.indexed.get() {
            self.buff_seq.bump(self.is_enemy());
        }
    }

    pub fn frame(&self) -> Frame {
        self.buff_seq.frame.get()
    }

    /// Seconds of one frame of the battle.
    pub fn dt(&self) -> f64 {
        self.frame().seconds
    }

    /// Write the HP.
    #[inline]
    pub(super) fn put_hp(&self, hp: f64) {
        if self.hp.replace(hp) != hp {
            self.buff_seq.health.set(self.buff_seq.health.get() + 1);
        }
    }

    pub(super) fn place_at(&mut self, (x, y): (f64, f64)) {
        self.place(x, y);
    }
}
