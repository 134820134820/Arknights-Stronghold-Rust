use super::super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttackType {
    Normal,
    Splash,
    Buff,
    Addition,
    None,
}
/// This tag identifies damage dealt without
/// modification. Other effects can check it
/// explicitly. Carrying the tag alone does
/// not suppress ordinary damage handling.
pub const DAMAGE_WITHOUT_MODIFY: &str = "damageWithoutModify";
/// Mark damage fully absorbed by a shield. The hit settles at zero,
/// but effects that require uncancelled damage ignore it.
pub const CANCELLED: &str = "cancelled";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Calculation {
    Base,
    Precomputed,
    Resolved,
}

/// Reasons a hit can be cancelled. A hit may list some of them as ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamageCancellation {
    Dodge,
    Block,
    Miss,
}

/// The mutable damage instance is shared by hit and calculation handlers. The
/// damaged event additionally carries the final amount after injury and HP guards.
#[derive(Clone, Debug)]
pub struct DamageEvent {
    pub source: Option<usize>,
    pub credit: Option<usize>,
    pub kind: DamageType,
    pub amount: f64,
    pub multiplier: f64,
    pub cancel: bool,
    pub missed: bool,
    pub path: Option<AttackPath>,
    pub attack_type: AttackType,
    /// A hit on a target other than the main target of the attack or area it belongs to.
    /// Independent of attack_type: most such hits are still Normal.
    pub off_target: bool,
    pub is_attack: bool,
    /// Volley number within this source, retained through projectile flight.
    pub source_attack: Option<u32>,
    pub ignore_sleep: bool,
    pub ignore_select: bool,
    pub element: Option<&'static str>,
    pub is_skill: bool,
    pub no_sp: bool,
    /// Cannot kill: HP is floored after the energy shield has been spent.
    pub nonlethal: bool,
    pub can_dodge: bool,
    pub ignored_cancellations: &'static [DamageCancellation],
    pub calculation: Calculation,
    /// Runs after successful HP settlement, including any death and skill triggers.
    pub(super) on_applied: Option<DamageApplied>,
    pub tags: Vec<&'static str>,
    /// The hit that explicitly triggered this one.
    pub parent: Option<Box<DamageEvent>>,
    marked_by: Vec<(std::any::TypeId, usize)>,
    pub def_ignore_flat: f64,
    pub def_ignore_pct: f64,
    pub res_ignore_flat: f64,
    pub res_ignore_pct: f64,
}
type DamageAppliedFn = dyn Fn(&mut Battle, usize, &DamageEvent);

#[derive(Clone)]
pub(super) struct DamageApplied(pub(super) Rc<DamageAppliedFn>);

impl std::fmt::Debug for DamageApplied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DamageApplied")
    }
}

impl DamageEvent {
    pub fn on_applied(&mut self, callback: impl Fn(&mut Battle, usize, &DamageEvent) + 'static) {
        self.on_applied = Some(DamageApplied(Rc::new(callback)));
    }

    pub(super) fn ignores_cancellation(&self, reason: DamageCancellation) -> bool {
        self.ignored_cancellations.contains(&reason)
    }

    /// A miss is recorded even when this hit ignores misses and is not cancelled.
    pub fn cancel_for(&mut self, reason: DamageCancellation) -> bool {
        self.missed |= reason == DamageCancellation::Miss;
        if self.ignores_cancellation(reason)
            || (reason == DamageCancellation::Dodge && !self.can_dodge)
        {
            return false;
        }
        self.cancel = true;
        true
    }

    pub fn new(source: Option<usize>, kind: DamageType, amount: f64) -> Self {
        Self {
            source,
            credit: source,
            kind,
            amount,
            multiplier: 1.,
            cancel: false,
            missed: false,
            path: None,
            attack_type: AttackType::Normal,
            off_target: false,
            is_attack: false,
            source_attack: None,
            ignore_sleep: false,
            ignore_select: false,
            element: None,
            is_skill: false,
            no_sp: false,
            nonlethal: false,
            can_dodge: true,
            ignored_cancellations: &[],
            calculation: Calculation::Base,
            on_applied: None,
            tags: Vec::new(),
            parent: None,
            marked_by: Vec::new(),
            def_ignore_flat: 0.,
            def_ignore_pct: 0.,
            res_ignore_flat: 0.,
            res_ignore_pct: 0.,
        }
    }
    /// Infer the attack type from the tags. `new` keeps Normal whatever the tags are.
    pub fn from_tags(
        source: Option<usize>,
        kind: DamageType,
        amount: f64,
        tags: Vec<&'static str>,
    ) -> Self {
        let mut event = Self::new(source, kind, amount);
        if tags
            .iter()
            .any(|tag| matches!(*tag, "dot" | "necrosis" | "apoptosis"))
        {
            event.attack_type = AttackType::Buff;
        }
        event.tags = tags;
        event
    }

    /// One tick of damage over time: no source, so nothing reacts to an attacker, but `credit` gets the
    /// damage.
    pub fn periodic(amount: f64, credit: Option<usize>) -> Self {
        let mut event = Self::from_tags(None, DamageType::True, amount, vec!["dot", "periodic"]);
        event.credit = credit;
        event.can_dodge = false;
        event
    }
    /// Per-instance marks survive hit → damaged. Nested hits start with an empty set.
    pub fn mark<T: 'static>(&mut self, owner: usize) {
        let key = (std::any::TypeId::of::<T>(), owner);
        if !self.marked_by.contains(&key) {
            self.marked_by.push(key);
        }
    }
    pub fn marked_by<T: 'static>(&self, owner: usize) -> bool {
        self.marked_by
            .contains(&(std::any::TypeId::of::<T>(), owner))
    }
    pub fn normal_or_splash(&self) -> bool {
        matches!(self.attack_type, AttackType::Normal | AttackType::Splash)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct StatusEvent {
    pub point: Option<Tile>,
    pub force: bool,
    pub resist_applied: bool,
    pub resistible: bool,
    pub status: Status,
    pub duration: f64,
    pub value: Option<f64>,
    /// Catalogue priority when it differs from the applied effect's value.
    pub stack_as: Option<f64>,
    pub cancel: bool,
    /// Report `entered` even when the status is already held.
    pub reenter: bool,
}

impl StatusEvent {
    /// A plain status, whose ground bind can be resisted.
    pub fn abnormal_creator(status: Status, duration: f64) -> Self {
        let mut event = Self::new(status, duration);
        event.resistible |= status == Status::Groundbind;
        event
    }

    pub fn new(status: Status, duration: f64) -> Self {
        Self {
            point: None,
            force: false,
            resist_applied: false,
            resistible: status.is_status_resistible(),
            status,
            duration,
            value: None,
            stack_as: None,
            cancel: false,
            reenter: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::engine) enum DamageOrigin {
    Direct(usize, AttackPath),
    Skill(usize),
    Additional(usize),
    Thorn(usize),
    Environmental(usize),
    Terrain,
    Deepsea,
    EnemyBleed,
    Share,
}

impl DamageOrigin {
    pub(in crate::engine) fn source(self) -> Option<usize> {
        match self {
            Self::Direct(index, _) | Self::Skill(index) | Self::Additional(index) => Some(index),
            Self::Thorn(_)
            | Self::Environmental(_)
            | Self::Share
            | Self::Terrain
            | Self::Deepsea
            | Self::EnemyBleed => None,
        }
    }

    pub(in crate::engine) fn credit(self) -> Option<usize> {
        match self {
            Self::Direct(index, _)
            | Self::Skill(index)
            | Self::Additional(index)
            | Self::Thorn(index)
            | Self::Environmental(index) => Some(index),
            Self::Share | Self::Terrain | Self::Deepsea | Self::EnemyBleed => None,
        }
    }
}

impl Battle {
    // A sleeping target is immune unless the hit or its attacker can hit sleepers.
    // Independent invulnerability is checked by the caller.
    pub(super) fn sleep_blocks(&self, target: usize, event: &DamageEvent) -> bool {
        self.actors[target].flag(Flag::Sleep)
            && !event.ignore_sleep
            && !event.source.is_some_and(|i| {
                self.actors[i]
                    .unit_content()
                    .is_some_and(|c| c.profile.hit_sleep)
            })
    }

    // A lifted-off target evades ground enemies, for both HP damage and elemental injury.
    pub(super) fn liftoff_evades(&self, target: usize, event: &DamageEvent) -> bool {
        self.actors[target].flag(Flag::Liftoff)
            && !event.ignore_select
            && event
                .source
                .is_some_and(|i| self.actors[i].is_enemy() && !self.actors[i].is_flying())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_and_from_tags_classify_tags_differently() {
        for tag in ["dot", "necrosis", "apoptosis"] {
            let mut request = DamageEvent::new(None, DamageType::Arts, 1.);
            request.tags.push(tag);
            assert_eq!(request.attack_type, AttackType::Normal);
            let legacy = DamageEvent::from_tags(None, DamageType::Arts, 1., vec![tag]);
            assert_eq!(legacy.attack_type, AttackType::Buff);
        }
        let legacy = DamageEvent::from_tags(None, DamageType::Arts, 1., vec!["periodic"]);
        assert_eq!(legacy.attack_type, AttackType::Normal);
    }
}
