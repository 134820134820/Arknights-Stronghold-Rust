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
pub enum DamageCancellation {
    Dodge,
    Block,
    Miss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CastPart {
    Strike,
    Effect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModifierKey {
    ChristineFeast,
}

/// The mutable damage instance is shared by hit and calculation handlers. The
/// damaged event additionally carries the final amount after injury and HP guards.
#[derive(Clone, Debug)]
pub struct DamageEvent {
    pub source: Option<usize>,
    /// The original source: whose doing the damage is for effects that look at it.
    pub credit: Option<usize>,
    /// Who a kill and the damage statistics count for: the source of the buff, skill or projectile that deals
    /// the damage. Damage calculated without a source still has one when a unit's buff deals it.
    pub killer: Option<usize>,
    pub kind: DamageType,
    pub amount: f64,
    pub multiplier: f64,
    pub cancel: bool,
    pub missed: bool,
    pub path: DamagePath,
    pub attack_type: AttackType,
    /// A hit on a target other than the main target of the attack or area it belongs to.
    /// Independent of attack_type: most such hits are still Normal.
    pub off_target: bool,
    cast: Option<(AttackCast, CastPart)>,
    pub modifier_key: Option<ModifierKey>,
    pub ignore_sleep: bool,
    pub ignore_select: bool,
    pub element: Option<&'static str>,
    pub is_skill: bool,
    pub no_sp: bool,
    /// Cannot kill: HP is floored after the energy shield has been spent.
    pub nonlethal: bool,
    /// Run dodge checks on the target. With `ignore_dodge`, roll for dodge and keep the hit.
    pub can_dodge: bool,
    pub ignored_cancellations: &'static [DamageCancellation],
    fixed_power: bool,
    /// Runs after successful HP settlement, including any death and skill triggers.
    pub(super) on_applied: Option<DamageApplied>,
    pub tags: Vec<&'static str>,
    pub parent_attack: Option<bool>,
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

impl AttackCast {
    pub fn damage(self, kind: DamageType, amount: f64, path: DamagePath, category: AttackType) -> DamageEvent {
        self.bind(DamageEvent::classified(Some(self.source), kind, amount, path, category))
    }

    pub fn effect_damage(self, kind: DamageType, amount: f64, path: DamagePath, category: AttackType) -> DamageEvent {
        self.bind_effect(DamageEvent::classified(Some(self.source), kind, amount, path, category))
    }

    fn bind_effect(self, mut hit: DamageEvent) -> DamageEvent {
        hit.cast = Some((self, CastPart::Effect));
        hit.is_skill = true;
        hit
    }

    pub fn bind(self, mut hit: DamageEvent) -> DamageEvent {
        assert!(hit.source.is_none() || hit.source == Some(self.source));
        hit.cast = Some((self, CastPart::Strike));
        hit
    }
}

impl Payload {
    pub fn cached_hit(self, b: &Battle, kind: DamageType, scale: f64, path: DamagePath, ty: AttackType) -> DamageEvent {
        self.value_hit(b, kind, self.atk * scale, path, ty)
    }

    pub fn value_hit(self, b: &Battle, kind: DamageType, amount: f64, path: DamagePath, ty: AttackType) -> DamageEvent {
        DamageEvent { fixed_power: true, ..self.hit(b, kind, amount, path, ty) }
    }
}

impl Landing {
    pub fn area_effect(self, b: &Battle, kind: DamageType, path: DamagePath, ty: AttackType) -> DamageEvent {
        self.impact.attack().bind_effect(self.damage(b, kind, self.attack_scale(), path, ty))
    }
}

impl DamageEvent {
    pub fn is_attack(&self) -> bool {
        self.attack().is_some()
    }

    pub fn attack(&self) -> Option<AttackCast> {
        let (cast, part) = self.cast?;
        (part == CastPart::Strike).then_some(cast)
    }

    pub fn source_attack(&self) -> Option<u32> {
        self.cast?.0.number
    }

    pub(super) fn attack_missed(&self) -> bool {
        self.cast.is_some_and(|(cast, _)| cast.missed)
            && matches!(self.kind, DamageType::Phys | DamageType::Arts)
    }

    pub fn on_applied(&mut self, callback: impl Fn(&mut Battle, usize, &DamageEvent) + 'static) {
        self.on_applied = Some(DamageApplied(Rc::new(callback)));
    }

    pub(super) fn ignores_cancellation(&self, reason: DamageCancellation) -> bool {
        self.ignored_cancellations.contains(&reason)
    }

    /// Protect against a dodge without losing any other cancellation protections.
    pub fn ignore_dodge(&mut self) {
        use DamageCancellation::{Block, Dodge, Miss};
        self.ignored_cancellations = match (
            self.ignores_cancellation(Block),
            self.ignores_cancellation(Miss),
        ) {
            (false, false) => &[Dodge],
            (true, false) => &[Block, Dodge],
            (false, true) => &[Miss, Dodge],
            (true, true) => &[Block, Miss, Dodge],
        };
    }

    pub fn cancel_for(&mut self, reason: DamageCancellation) -> bool {
        if self.cancel {
            return false;
        }
        self.missed |= reason == DamageCancellation::Miss;
        if self.ignores_cancellation(reason)
            || (reason == DamageCancellation::Dodge && !self.can_dodge)
        {
            return false;
        }
        self.cancel = true;
        true
    }

    pub fn classified(
        source: Option<usize>,
        kind: DamageType,
        amount: f64,
        path: DamagePath,
        attack_type: AttackType,
    ) -> Self {
        Self {
            source,
            credit: source,
            killer: source,
            kind,
            amount,
            multiplier: 1.,
            cancel: false,
            missed: false,
            path,
            attack_type,
            off_target: false,
            cast: None,
            modifier_key: None,
            ignore_sleep: false,
            ignore_select: false,
            element: None,
            is_skill: false,
            no_sp: false,
            nonlethal: false,
            can_dodge: true,
            ignored_cancellations: &[],
            fixed_power: false,
            on_applied: None,
            tags: Vec::new(),
            parent_attack: None,
            marked_by: Vec::new(),
            def_ignore_flat: 0.,
            def_ignore_pct: 0.,
            res_ignore_flat: 0.,
            res_ignore_pct: 0.,
        }
    }
    pub fn from_value(
        owner: usize, kind: DamageType, amount: f64, path: DamagePath, attack_type: AttackType,
    ) -> Self {
        Self { fixed_power: true, ..Self::classified(Some(owner), kind, amount, path, attack_type) }
    }

    pub(super) fn calculation_source(&self) -> Option<usize> {
        self.source.filter(|_| !self.fixed_power)
    }

    pub fn classified_sourceless(
        kind: DamageType,
        amount: f64,
        original: Option<usize>,
        killer: Option<usize>,
        path: DamagePath,
        attack_type: AttackType,
    ) -> Self {
        let mut event = Self::classified(None, kind, amount, path, attack_type);
        event.credit = original;
        event.killer = killer;
        event
    }

    /// Damage whose original source and killer are `unit`, whatever its own source is.
    pub fn attribute_to(&mut self, unit: Option<usize>) {
        self.credit = unit;
        self.killer = unit;
    }

    pub fn periodic(
        amount: f64,
        credit: Option<usize>,
        path: DamagePath,
        attack_type: AttackType,
    ) -> Self {
        let mut event = Self::classified(None, DamageType::True, amount, path, attack_type);
        event.attribute_to(credit);
        event.tags = vec!["dot", "periodic"];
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
    /// What ranks a valued status among the grants of its group when that is not its value (`Grant`).
    pub rank: Option<f64>,
    /// The buff of a valued status that is not the catalogue's own one: only its sources take turns on a unit.
    pub group: Option<&'static str>,
    pub own: bool,
    pub cancel: bool,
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
            rank: None,
            group: None,
            own: matches!(status, Status::Fear | Status::Attract),
            cancel: false,
        }
    }

    /// The status `source` ends itself.
    pub fn own(status: Status, duration: f64) -> Self {
        Self { own: true, ..Self::new(status, duration) }
    }

    /// The key of `source`'s own buff of `status`.
    pub(in crate::engine) fn own_key(status: Status, source: Option<usize>) -> String {
        format!("{}:{}", status.key(), source.map_or(0, |i| i + 1))
    }

    /// A valued status given by the unit's own buff `group` of nothing but a final scaler (Slow, DefDown).
    pub fn scaler(status: Status, group: &'static str, duration: f64, value: f64) -> Self {
        let mut event = Self::new(status, duration);
        event.value = Some(value);
        event.rank = Some(0.);
        event.group = Some(group);
        event
    }

    pub(in crate::engine) fn group_key(&self) -> &'static str {
        self.group.unwrap_or(self.status.key())
    }

    pub(in crate::engine) fn grant(&self, value: f64) -> Grant {
        Grant::ranked(value, self.rank.unwrap_or(value))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::engine) enum DamageOrigin {
    Direct(usize, DamagePath),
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
    fn transfers_extend_tags_and_marks_in_order() {
        let mut hit = DamageEvent::classified(None, DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal);
        hit.tags = vec!["skill", "addition", "chain"];
        hit.tags.extend(["chain", "share"]);
        assert_eq!(hit.tags, ["skill", "addition", "chain", "chain", "share"]);
        hit.mark::<u8>(1);
        hit.mark::<u8>(1);
        hit.mark::<u8>(2);
        hit.mark::<u16>(1);
        assert_eq!(hit.marked_by.len(), 3);
        assert!(hit.marked_by::<u8>(2) && hit.marked_by::<u16>(1));
        assert!(!hit.marked_by::<u16>(2));
    }

    #[test]
    fn damage_tags_do_not_decide_normal_or_splash_effects() {
        let mut hit = DamageEvent::classified(None, DamageType::Arts, 1., DamagePath::NotApplicable, AttackType::Normal);
        hit.tags = vec!["dot", "necrosis", "apoptosis"];
        hit.attack_type = AttackType::Normal;
        assert!(hit.normal_or_splash());
        hit.attack_type = AttackType::Buff;
        assert!(!hit.normal_or_splash());
    }
}
