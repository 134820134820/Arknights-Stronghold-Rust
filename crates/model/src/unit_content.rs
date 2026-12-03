pub use crate::combat::{
    DamageType, Projectile, SkillTrigger, Status, StatusImmunity, TargetPriority, TriggerCondition,
};

use crate::rng::Rng;

pub type Range = Vec<[i32; 2]>;
pub type Mods = Vec<(String, f64)>;

#[derive(Clone, Debug)]
pub struct UnitStats {
    pub max_hp: f64,
    pub atk: f64,
    pub def: f64,
    pub res: f64,
    pub aspd: f64,
    pub bat: f64,
    pub block_count: f64,
    pub cost: f64,
    pub respawn_time: f64,
    pub sp_recovery: f64,
    pub taunt: f64,
    pub mass: f64,
    pub hp_regen: f64,
}

#[derive(Clone, Debug)]
pub struct AttackProfile {
    pub doll: Option<DollProfile>,
    pub attack: String,
    pub damage: DamageType,
    pub projectile: Projectile,
    pub priority: Option<TargetPriority>,
    pub can_hit_fly: bool,
    pub hit_sleep: bool,
    pub hit_all_blocked: bool,
    pub all_in_range: bool,
    pub skip_enemy_buff: Option<&'static str>,
    pub ground_only: bool,
    pub range_tiles: bool,
    pub no_heal: bool,
    pub no_attack: bool,
    pub no_attack_unless_skill: bool,
    pub hits: usize,
    pub max_targets: usize,
    pub radius: Option<f64>,
    pub splash_radius: f64,
    pub splash_scale: f64,
    pub aftershocks: Option<(usize, f64)>,
    pub splash_others_only: bool,
    pub fly_scale: f64,
    pub blocked_scale: f64,
    pub front_scale: Option<(Range, f64)>,
    pub unblocked_scale: f64,
    pub status: Option<HitStatus>,
    pub heal_count: usize,
    pub element_heal_ratio: f64,
    pub dp_on_kill: f64,
    pub chain: Option<Chain>,
    pub heal_chain: Option<(usize, f64, f64)>,
    pub ranged_scale: Option<f64>,
    pub two_hit_chance: f64,
    pub impact_critical: Option<(f64, f64)>,
    pub funnel: Option<Funnel>,
    pub stored_energy_cap: usize,
    pub binding_attack: Option<BindingAttack>,
    pub reinforcement_scale: Option<f64>,
    pub far_heal_scale: Option<f64>,
    pub trait_behavior: Option<TraitBehavior>,
}

#[derive(Clone, Copy, Debug)]
pub enum TraitBehavior {
    Tactician,
    Craftsman,
    /// Prefer a melee attack on a blocked enemy, or an own-tile target if ranged targeting fails.
    CloseMelee,
    Bearer,
    /// Include tiles occupied by enemies held by owned summons in targeting.
    OwnedSummonBlockRange {
        blocked_scale: f64,
    },

    Merchant {
        interval: f64,
        cost: f64,
    },
    /// 失去最大生命的一部分，每秒结算并保留至少 1 HP。
    Geek {
        hp_drain: f64,
    },
    /// 阵法术师: DEF × / RES + while no skill runs.
    Phalanx {
        def: f64,
        res: f64,
    },
    /// 解放者: ATK ramp while the skill is off, no block.
    Librator {
        max: f64,
        time: f64,
        init: f64,
    },
    /// 吟游者: hpRegen of ATK × ratio on the allies in range.
    Bard {
        ratio: f64,
    },
    InitialFlag {
        key: &'static str,
        flag: &'static str,
    },
    /// 武者: every HP damage dealt to an enemy heals `heal` (self heal through 禁疗).
    Musha {
        heal: f64,
    },
    /// 咒愈师: every damage dealt to an enemy heals the lowest-HP injured ally in range by damage × ratio.
    Incantation {
        ratio: f64,
    },
    /// 收割者: up to blockCnt self heals of `heal` per 0.05 s window, delivered 0.12 s apart.
    Reaper {
        heal: f64,
        ignore_buff_damage: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct DollProfile {
    pub duration: f64,
    pub token_hp: f64,
    pub no_attack: bool,
    pub hits_fly: bool,
}

#[derive(Clone, Debug)]
pub struct BindingAttack {
    pub probability: f64,
    pub active_multiplier: f64,
    pub duration: f64,
}

#[derive(Clone, Debug)]
pub struct Funnel {
    pub initial: f64,
    pub increment: f64,
    pub maximum: f64,
}

impl Funnel {
    pub fn next_scale(&self, held: Option<f64>) -> f64 {
        held.map_or(self.initial, |v| self.maximum.min(v + self.increment))
    }
}

#[derive(Clone, Debug)]
pub struct HitStatus {
    pub status: Status,
    pub duration: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Chain {
    pub count: usize,
    pub falloff: f64,
    pub sluggish: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillKind {
    Passive,
    Duration,
    Instant,
    Charges,
    Ammo,
    Toggle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpType {
    Time,
    Attack,
    Hurt,
    None,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum FunnelAttack {
    #[default]
    Standard,
    BodyHits(std::num::NonZeroUsize),
    /// The hits themselves carry the independently tracked ramp of each target.
    Released,
}

#[derive(Clone, Debug, Default)]
pub struct SkillAttack {
    pub hit_status: Option<HitStatus>,
    pub can_hit_fly: Option<bool>,
    pub splash_hits_fly: bool,
    pub fortress_melee_splash: bool,
    pub chain: Option<Chain>,
    pub enabled: bool,
    pub all_in_range: bool,
    pub suppress_funnel: bool,
    pub funnel_attack: FunnelAttack,
    pub attack_scale: Option<f64>,
    pub heal_scale: Option<f64>,
    pub hits: Option<usize>,
    pub splash_radius: Option<f64>,
    pub no_attack: bool,
    pub damage: Option<DamageType>,
    pub projectile: Option<Projectile>,
    pub heal_count: Option<usize>,
    /// Extra chain jumps while this skill is active.
    pub heal_chain_extra_hops: Option<usize>,
    /// Continue a chain through the healer without spending a falloff step.
    pub heal_chain_skip_self_falloff: bool,
    /// The pending heal requires a patient at or below this ratio at cast and acquisition.
    pub heal_hp_at_most: Option<f64>,
    pub push: Option<f64>,
    pub hit_all_blocked: Option<bool>,
    pub heal_hit_sp: f64,
    pub self_heal_barrier: Option<HealBarrier>,
    pub ignore_ranged_scale: bool,
    /// The full-strength ranged hit belongs to the attack profile fixed at launch, not to the live skill.
    pub ranged_scale_at_launch: bool,
    pub target_atk_debuff: Option<(f64, f64)>,
}

#[derive(Clone, Debug)]
pub struct HealBarrier {
    pub heal_ratio: f64,
    pub cap_ratio: f64,
    pub decay_per_second: f64,
}

impl HealBarrier {
    pub fn key(&self) -> &'static str {
        "varkis:barrier"
    }
}

#[derive(Clone, Debug)]
pub struct SkillContent {
    pub id: String,
    pub kind: SkillKind,
    pub sp_type: SpType,
    pub rule: SkillTrigger,
    pub trigger_range: Option<Range>,
    /// SkillTrigger::Official: the client's list, its skill range (rangeId) and custom range (skillRangeDict).
    pub trigger_conditions: Vec<TriggerCondition>,
    pub trigger_skill_range: Option<Range>,
    pub trigger_custom_range: Option<Range>,
    pub begin_anim: f64,
    pub trigger_allies: bool,
    pub ally_targets: Option<bool>,
    pub requires_free_summon_tile: bool,
    pub trigger_heal: Option<bool>,
    pub trigger_flying_in_skill_range: bool,
    pub range: Option<Range>,
    pub range_extend: Option<i32>,
    pub no_range_extend: bool,
    pub target_priority: Option<TargetPriority>,
    pub max_targets: Option<usize>,
    pub duration: f64,
    pub cost: f64,
    pub init_sp: f64,
    pub charges: usize,
    pub ammo: usize,
    pub uses_cartridges: bool,
    pub manual: bool,
    pub activate_on_deploy: bool,
    pub no_heal: bool,
    pub no_events: bool,
    pub mods: Mods,
    pub attack: SkillAttack,
    pub start: Vec<SkillStart>,
    pub attack_allies_and_ignore_abnormal: bool,
    pub release_funnel: Option<ReleasedFunnel>,
    pub periodic_damage_to_bound: Option<PeriodicDamage>,
}

#[derive(Clone, Debug)]
pub struct PeriodicDamage {
    pub interval: f64,
    pub scale: f64,
}

#[derive(Clone, Debug)]
pub struct ReleasedFunnel {
    pub probability: f64,
    pub stun: f64,
}

impl ReleasedFunnel {
    pub fn stun(&self, target_alive: bool, rng: &mut Rng) -> Option<f64> {
        (self.stun > 0.0 && target_alive && rng.draw() < self.probability).then_some(self.stun)
    }
}

#[derive(Clone, Debug)]
pub enum SkillStart {
    Dp(f64),
    RangeArts {
        range: Range,
        scale: f64,
        hits: usize,
        stun: f64,
    },
    StatusInRange(HitStatus),
    StatusInGrid {
        status: HitStatus,
        range: Range,
        ground_only: bool,
    },
    SelfStatus(HitStatus),
    ChainRecovery {
        ratio: f64,
        duration: f64,
        heal: f64,
    },
    Spirit(SpiritSkill),
}

#[derive(Clone, Copy, Debug)]
pub struct SpiritSkill {
    pub interval: f64,
    pub count: usize,
    pub radius: f64,
    pub arts_scale: f64,
    pub neural_scale: f64,
}

#[derive(Clone, Debug)]
pub enum Talent {
    TimedAttackSpeed {
        interval: f64,
        step: f64,
        cap: usize,
    },
    Permanent {
        key: String,
        mods: Mods,
    },
    /// A permanent buff installed on matching starting operators of this player's roster.
    RosterPermanent {
        key: String,
        mods: Mods,
        characters: &'static [&'static str],
        sourced: bool,
    },
    WhileDeployed {
        key: String,
        mods: Mods,
    },
    WhileBlocking {
        key: String,
        mods: Mods,
    },
    AfterDeployment {
        key: String,
        after: f64,
        mods: Mods,
    },
    DefenseAura {
        key: String,
        range: Range,
        defense: f64,
    },
    DefWhileBlocking {
        key: String,
        percent: f64,
    },
    AspdWhileUnblocked {
        key: String,
        aspd: f64,
    },
    SkillDefenseAura {
        key: String,
        range: Range,
        percent: f64,
    },
    ProtectAura {
        ratio: f64,
        resistance: f64,
    },
    NationAttackScale {
        scale: f64,
    },
    HealOnSkillEnd {
        ratio: f64,
    },
    ReduceDamageFromBlocked {
        scale: f64,
    },
    StudentSkillAspdAura {
        aspd: f64,
    },
    GroundRangeAttackSpeed {
        aspd: f64,
    },
    BurstDamageScale {
        scale: f64,
    },
    DeathArts {
        scale: f64,
        radius: f64,
        stun: f64,
    },
    HealNearbyDeath {
        ratio: f64,
        range: Option<Range>,
    },
    ReducePhysicalAboveHp {
        ratio: f64,
        resistance: f64,
    },
    DeployCostDiscount {
        cut: f64,
        cap: f64,
        every: bool,
    },
    InitialDp(f64),
    AmmoAfterDeployment {
        after: f64,
        ammo: f64,
    },
    WoundedTargetScale {
        step: f64,
        increase: f64,
    },
    FrontTileCrit {
        base: f64,
        front: f64,
        scale: f64,
    },
    MainHitCritStun {
        probability: f64,
        scale: f64,
        stun: f64,
    },
    LowHpSkillHeal {
        ratio: f64,
        scale: f64,
    },
    BlockedTargetScale {
        unblocked: f64,
    },
    AttackCritBuff {
        normal: f64,
        active: f64,
        atk_pct: f64,
    },
    LowHpTargetScale {
        ratio: f64,
        scale: f64,
    },
}

impl Talent {
    pub fn held_buff_key(&self) -> Option<&str> {
        match self {
            Self::WhileDeployed { key, .. }
            | Self::WhileBlocking { key, .. }
            | Self::DefWhileBlocking { key, .. }
            | Self::AspdWhileUnblocked { key, .. } => Some(key),
            _ => None,
        }
    }

    pub fn protect_aura(&self, hp_ratio: f64) -> Option<(f64, Mods)> {
        match *self {
            Self::ProtectAura { ratio, resistance } if hp_ratio > ratio => {
                let multiplier = 1.0 - resistance;
                Some((
                    resistance,
                    vec![
                        ("physTakenMul".into(), multiplier),
                        ("artsTakenMul".into(), multiplier),
                    ],
                ))
            }
            _ => None,
        }
    }

    pub fn nation_attack_multiplier(
        scale: f64,
        source_nation: &str,
        target_hp: f64,
        source_hp: f64,
    ) -> f64 {
        if source_nation == "minos" && scale >= 1.0 && target_hp <= source_hp {
            scale
        } else {
            1.0
        }
    }

    // Only main attack hits roll critical chance. The caller keeps the result with that damage instance.
    pub fn outgoing_hit(
        &self,
        amount: &mut f64,
        hp_ratio: f64,
        blocked: bool,
        main: bool,
        front: bool,
        rng: &mut Rng,
    ) -> Option<f64> {
        match *self {
            Self::WoundedTargetScale { step, increase } => {
                let lost = (1.0 - hp_ratio).clamp(0.0, 1.0);
                if lost > 0.0 {
                    *amount *= 1.0 + (lost / step) * increase;
                }
            }
            Self::FrontTileCrit {
                base,
                front: probability_in_front,
                scale,
            } if main => {
                let probability = if front { probability_in_front } else { base };
                if probability > 0.0 && rng.draw() < probability {
                    *amount *= scale;
                }
            }
            Self::MainHitCritStun {
                probability,
                scale,
                stun,
            } if main && probability > 0.0 && rng.draw() < probability => {
                *amount *= scale;
                return Some(stun);
            }
            Self::BlockedTargetScale { unblocked } if !blocked => *amount *= unblocked,
            Self::LowHpTargetScale { ratio, scale } if hp_ratio < ratio => *amount *= scale,
            _ => {}
        }
        None
    }

    pub fn incoming_hit(&self, damage: DamageType, hp_ratio: f64) -> f64 {
        match *self {
            Self::ReducePhysicalAboveHp { ratio, resistance }
                if damage == DamageType::Phys && hp_ratio > ratio =>
            {
                1.0 - resistance
            }
            _ => 1.0,
        }
    }

    pub fn outgoing_heal(&self, active: bool, direct: bool, hp_ratio: f64) -> f64 {
        match *self {
            Self::LowHpSkillHeal { ratio, scale } if active && direct && hp_ratio < ratio => scale,
            _ => 1.0,
        }
    }

    pub fn attack_crit_buff(&self, active: bool, rng: &mut Rng) -> Option<f64> {
        let Self::AttackCritBuff {
            normal,
            active: during_skill,
            atk_pct,
        } = *self
        else {
            return None;
        };
        let probability = if active { during_skill } else { normal };
        (probability > 0.0 && rng.draw() < probability).then_some(atk_pct)
    }

    pub fn extra_ammo(&self, elapsed: f64) -> f64 {
        match *self {
            Self::AmmoAfterDeployment { after, ammo } if ammo > 0.0 && elapsed + 1e-9 >= after => {
                ammo
            }
            _ => 0.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TokenSpawnFlags {
    pub before: Vec<(&'static str, serde_json::Value)>,
    pub after: Vec<(&'static str, serde_json::Value)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeploymentPosition {
    Melee,
    Ranged,
    Either,
    Other,
}

impl SkillContent {
    /// The official list as data writes it ("" for any other rule).
    pub fn trigger_conditions_label(&self) -> String {
        self.trigger_conditions
            .iter()
            .map(|c| format!("{c:?}"))
            .collect::<Vec<_>>()
            .join("+")
    }
    pub fn timed_at_deployment(&mut self, duration: f64) {
        self.kind = SkillKind::Duration;
        self.activate_on_deploy = true;
        self.duration = duration;
        self.cost = 0.0;
        self.sp_type = SpType::None;
        self.rule = SkillTrigger::Never;
    }
}
