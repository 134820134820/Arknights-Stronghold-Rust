#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamageType {
    Phys,
    Arts,
    True,
    Heal,
    None,
    Element,
    Elemental,
}

impl DamageType {
    /// Accepts the normalized names and their common aliases.
    pub fn from_data(raw: &str) -> Option<Self> {
        Some(match raw.to_ascii_lowercase().as_str() {
            value if value.starts_with("phys") => Self::Phys,
            value if value.starts_with("mag") => Self::Arts,
            "arts" => Self::Arts,
            "true" | "real" | "pure" => Self::True,
            "heal" | "healing" => Self::Heal,
            "none" | "no" | "no_damage" => Self::None,
            "element" => Self::Element,
            "elemental" => Self::Elemental,
            _ => return None,
        })
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Phys => "phys",
            Self::Arts => "arts",
            Self::True => "true",
            Self::Heal => "heal",
            Self::None => "none",
            Self::Element => "element",
            Self::Elemental => "elemental",
        }
    }
}

/// How a projectile gets to its target: it chases at `speed` tiles a second, or (speed 0) hits after `wait` seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Throw {
    pub speed: f64,
    pub wait: f64,
}

impl From<f64> for Throw {
    fn from(speed: f64) -> Self {
        Self { speed, wait: 0. }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projectile {
    None,
    /// Projectile used by this attack. An empty entry means an instant hit.
    Thrown(Throw),
    Beam,
    Arrow,
    Bolt,
    Bomb,
    Chakram,
    Lob,
    Orb,
    Drone,
    Boomerang,
}

impl Projectile {
    pub const BOOMERANG_SPEED: f64 = 15.; // tiles per second

    pub fn from_data(raw: &str) -> Option<Self> {
        Some(match raw {
            "" | "none" => Self::None,
            "beam" => Self::Beam,
            "arrow" => Self::Arrow,
            "bolt" => Self::Bolt,
            "bomb" => Self::Bomb,
            "chakram" => Self::Chakram,
            "lob" => Self::Lob,
            "orb" => Self::Orb,
            "drone" => Self::Drone,
            "boomerang" => Self::Boomerang,
            _ => return None,
        })
    }

    pub const fn throw(self) -> Option<Throw> {
        let speed = match self {
            Self::None | Self::Beam => return None,
            Self::Thrown(throw) => return Some(throw),
            Self::Arrow => 14.,
            Self::Bolt => 11.,
            Self::Bomb | Self::Lob => 8.,
            Self::Chakram => 12.,
            Self::Orb => 10.,
            Self::Drone => 16.,
            Self::Boomerang => Self::BOOMERANG_SPEED,
        };
        Some(Throw { speed, wait: 0. })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetPriority {
    #[default]
    Default,
    Fly,
    Elite,
    LowDef,
    HighDef,
    LowHp,
    Nearest,
    Farthest,
    Heaviest,
    NotBurst,
    Ranged,
    /// Whoever is blocked, by anyone.
    Blocked,
    Forward,
}

impl TargetPriority {
    pub fn from_data(raw: &str) -> Option<Self> {
        Some(match raw {
            "" | "default" => Self::Default,
            "fly" | "FLY_FIRST" => Self::Fly,
            "lowDef" | "LOW_DEF" | "lowestDef" => Self::LowDef,
            "lowHp" | "lowestHp" => Self::LowHp,
            "nearest" => Self::Nearest,
            "farthest" => Self::Farthest,
            "heaviest" => Self::Heaviest,
            "notBurst" => Self::NotBurst,
            "ranged" | "RANGED" => Self::Ranged,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillTrigger {
    Default,
    Never,
    TakeDamage,
    SpFull,
    Search,
    CustomRange,
    SkillRange,
    ActiveRange,
    WholeField,
    /// A skill can activate when any of its listed conditions is met.
    Official,
}

impl SkillTrigger {
    pub fn from_data(raw: &str) -> Option<Self> {
        Some(match raw.to_ascii_uppercase().as_str() {
            "DEFAULT" => Self::Default,
            "NEVER" | "MANUAL" => Self::Never,
            "TAKE_DAMAGE" => Self::TakeDamage,
            "SP_FULL" | "ALWAYS" => Self::SpFull,
            "SEARCH" => Self::Search,
            "SKILL_RANGE" => Self::SkillRange,
            "ACTIVE_RANGE" => Self::ActiveRange,
            "GDGLOW_SKILL_2" => Self::WholeField,
            "OFFICIAL" => Self::Official,
            value if value.starts_with("CUSTOM_RANGE") => Self::CustomRange,
            _ => return None,
        })
    }
}

/// One condition that can trigger an
/// operator's automatic skill activation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerCondition {
    Always,
    OnTakeDamage,
    AttackRangeEnemy,
    SkillRangeEnemy,
    CustomRangeEnemy,
    AttackRangeAlly,
    SkillRangeAlly,
    CustomRangeAlly,
    CombatOrAttack,
    GlobalRangeEnemy,
    InvalidInSkill,
}

impl TriggerCondition {
    pub fn from_data(raw: &str) -> Option<Self> {
        Some(match raw {
            "ALWAYS" => Self::Always,
            "ON_TAKE_DAMAGE" => Self::OnTakeDamage,
            "ATTACK_RANGE_ENEMY" => Self::AttackRangeEnemy,
            "SKILL_RANGE_ENEMY" => Self::SkillRangeEnemy,
            "CUSTOM_RANGE_ENEMY" => Self::CustomRangeEnemy,
            "ATTACK_RANGE_ALLY" => Self::AttackRangeAlly,
            "SKILL_RANGE_ALLY" => Self::SkillRangeAlly,
            "CUSTOM_RANGE_ALLY" => Self::CustomRangeAlly,
            "COMBAT_OR_ATTACK" => Self::CombatOrAttack,
            "GLOBAL_RANGE_ENEMY" => Self::GlobalRangeEnemy,
            "INVALID_IN_SKILL" => Self::InvalidInSkill,
            _ => return None,
        })
    }
}

/// Record the reason when a unit leaves the battlefield.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeathReason {
    Absorbed,
    ForcedExit,
    Killed,
    Leak,
    Retreat,
    Merchant,
    Expired,
    Raid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusImmunity {
    Attract,
    Levitate,
    Teleport,
    Stun,
    Silence,
    Freeze,
    Fear,
    Tremble,
    Groundbind,
    Sleep,
    Nightmare,
    Palsy,
}

impl StatusImmunity {
    pub fn from_data(raw: &str) -> Option<Self> {
        Some(match raw {
            "attract" => Self::Attract,
            "stun" => Self::Stun,
            "silence" => Self::Silence,
            "frozen" => Self::Freeze,
            "feared" => Self::Fear,
            "groundbound" | "groundBound" => Self::Groundbind,
            "disarmedcombat" | "disarmedCombat" => Self::Tremble,
            "sleep" => Self::Sleep,
            "nightmare" | "NIGHTMARE" => Self::Nightmare,
            "palsy" => Self::Palsy,
            "levitate" => Self::Levitate,
            name if ["teleport", "transmit", "exile"]
                .iter()
                .any(|kind| name.to_ascii_lowercase().contains(kind)) =>
            {
                Self::Teleport
            }
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Attract,
    Fear,
    Sleep,
    Levitate,
    Groundbind,
    DefDown,
    Fragile,
    Resist,
    Weaken,
    ArtsFragile,
    ElementalFragile,
    Stun,
    Sluggish,
    Slow,
    Cold,
    Freeze,
    Stealth,
    Reveal,
    Tremble,
    Disarm,
    Silence,
    Camou,
    Bind,
    Palsy,
    Taunt,
}

impl Status {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Stun => "stun",
            Self::Attract => "attract",
            Self::Fear => "fear",
            Self::Sleep => "sleep",
            Self::Sluggish => "sluggish",
            Self::Slow => "slow",
            Self::Levitate => "levitate",
            Self::Groundbind => "groundbind",
            Self::DefDown => "defDown",
            Self::Fragile => "fragile",
            Self::Resist => "resist",
            Self::Weaken => "weaken",
            Self::ArtsFragile => "artsFragile",
            Self::ElementalFragile => "elemFragile",
            Self::Cold => "cold",
            Self::Freeze => "freeze",
            Self::Stealth => "stealth",
            Self::Reveal => "reveal",
            Self::Tremble => "tremble",
            Self::Disarm => "disarm",
            Self::Silence => "silence",
            Self::Camou => "camou",
            Self::Bind => "bind",
            Self::Palsy => "palsy",
            Self::Taunt => "taunt",
        }
    }

    /// Status resistance shortens eligible
    /// effects. These include stun, freeze,
    /// attraction, cold and fear. Sleep is
    /// distinct from doze. Ordinary sleep,
    /// levitation, bind, silence, both disarms and
    /// movement slows do not automatically
    /// qualify. An effect can explicitly allow
    /// resistance, as the bond's ground bind does.
    pub const fn is_status_resistible(self) -> bool {
        matches!(
            self,
            Self::Stun | Self::Freeze | Self::Cold | Self::Fear | Self::Attract
        )
    }

    pub const fn is_abnormal(self) -> bool {
        !matches!(
            self,
            Self::Stealth
                | Self::Reveal
                | Self::Camou
                | Self::Fragile
                | Self::Resist
                | Self::Weaken
                | Self::ElementalFragile
                | Self::ArtsFragile
                | Self::Taunt
                | Self::DefDown
        )
    }

    /// Some statuses are emitted as standalone buffs.
    pub fn abnormal_buff_key(key: &str) -> bool {
        matches!(
            key,
            "stun"
                | "freeze"
                | "cold"
                | "sleep"
                | "silence"
                | "fear"
                | "attract"
                | "tremble"
                | "bind"
                | "levitate"
                | "groundbind"
                | "groundbind:resistible"
                | "disarm"
                | "palsy"
                | "sluggish"
                | "slow"
        )
    }

    pub const fn immunity(self) -> Option<StatusImmunity> {
        match self {
            Self::Attract => Some(StatusImmunity::Attract),
            Self::Stun => Some(StatusImmunity::Stun),
            Self::Silence => Some(StatusImmunity::Silence),
            Self::Freeze => Some(StatusImmunity::Freeze),
            Self::Fear => Some(StatusImmunity::Fear),
            Self::Tremble => Some(StatusImmunity::Tremble),
            Self::Groundbind => Some(StatusImmunity::Groundbind),
            Self::Sleep => Some(StatusImmunity::Sleep),
            Self::Palsy => Some(StatusImmunity::Palsy),
            Self::Levitate => Some(StatusImmunity::Levitate),
            _ => None,
        }
    }
}

/// After each miss, increase the chance by this constant. Reset on success for a long-run rate of `probability`.
pub fn prd_constant(probability: f64) -> f64 {
    let probability = (probability * 100.).round_ties_even() / 100.;
    if !(0. < probability && probability < 1.) {
        return if probability >= 1. { 1. } else { 0. };
    }
    let mut lo = 0.;
    let mut hi = probability;
    for _ in 0..50 {
        let mid = (lo + hi) / 2.;
        let (mut expected, mut not_yet) = (0., 1.);
        for roll in 1..=((1_f64 / mid).ceil() as u64).saturating_add(1) {
            if not_yet <= 0. {
                break;
            }
            let chance = (roll as f64 * mid).min(1.);
            expected += roll as f64 * not_yet * chance;
            not_yet *= 1. - chance;
        }
        if expected.recip() < probability {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_aliases_keep_their_combat_meanings() {
        assert_eq!(DamageType::from_data("MAGIC"), Some(DamageType::Arts));
        assert_eq!(DamageType::from_data("PURE"), Some(DamageType::True));
        assert_eq!(
            TargetPriority::from_data("lowestDef"),
            Some(TargetPriority::LowDef)
        );
        assert_eq!(
            TargetPriority::from_data("FLY_FIRST"),
            Some(TargetPriority::Fly)
        );
        assert_eq!(
            SkillTrigger::from_data("always"),
            Some(SkillTrigger::SpFull)
        );
        assert_eq!(
            SkillTrigger::from_data("CUSTOM_RANGE_2"),
            Some(SkillTrigger::CustomRange)
        );
        assert_eq!(SkillTrigger::from_data("unsupported-trigger"), None);
        assert_eq!(Projectile::from_data(""), Some(Projectile::None));
    }
}
