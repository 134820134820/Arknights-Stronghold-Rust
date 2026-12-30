pub use crate::combat::{
    DamageType, Projectile, SkillTrigger, Status, StatusImmunity, TargetPriority, TriggerCondition,
};

use crate::projectile_flight::AftershockTiming;
use crate::rng::Rng;
use crate::wave_content::{Frame, event_steps_from};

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

/// A flinger's aftershocks after each main hit.
#[derive(Clone, Copy, Debug)]
pub struct Aftershocks {
    pub count: usize,
    pub scale: f64,
    pub timing: AftershockTiming,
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
    pub take_enemy_buff: Option<&'static str>,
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
    pub aftershocks: Option<Aftershocks>,
    pub splash_others_only: bool,
    /// The splash misses flyers whatever the main target may be.
    pub splash_ground_only: bool,
    /// The splash targets of the attack are SPLASH hits (dynamic_attack_type); otherwise NORMAL like the main one.
    pub splash_dynamic: bool,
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
    /// How the default attack's heal reaches its target (heal_flight; None for a unit that does not heal).
    pub heal_flight: Option<crate::heal_flight::HealFlight>,
    /// Profession trait run by the profession listeners.
    pub trait_behavior: Option<TraitBehavior>,
}

#[derive(Clone, Copy, Debug)]
pub enum TraitBehavior {
    Craftsman,
    HeavyTarget { min_mass: f64, scale: f64 },
    BlockedDamage { scale: f64 },
    SwordSkillDamage { scale: f64 },
    DistanceDamage { min: f64, max: f64, bonus: f64 },
    Focus { own_mark: bool },
    NearTarget { scale: f64 },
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
    /// A named, persistent flag installed before the kit's talents.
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
    /// The hits themselves carry the independently tracked ramp of each target.
    Released,
}

#[derive(Clone, Debug, Default)]
pub struct SkillAttack {
    pub hit_status: Option<HitStatus>,
    pub can_hit_fly: Option<bool>,
    pub splash_hits_fly: bool,
    /// The projectile can hit invisible targets.
    pub splash_hits_invisible: bool,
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
    /// Always use launch ATK.
    pub cached_atk: bool,
    pub no_attack: bool,
    pub damage: Option<DamageType>,
    pub projectile: Option<Projectile>,
    /// A locked spell whose target has become invalid still fires, at the position chosen for it.
    pub emit_to_input_position: bool,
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
    /// The full-strength ranged hit is decided by the attack profile at launch.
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
    /// The remaining effect is the cast itself (channel or linked strikes).
    pub channelled: bool,
    pub id: String,
    /// `skill_cast_trigger::cast_trigger` of the skill.
    pub cast_trigger: Option<Option<&'static crate::skill_cast_trigger::CastTrigger>>,
    /// The projectile it fires in the attack's place vanishes once its source is gone.
    pub stops_with_source: bool,
    pub kind: SkillKind,
    pub sp_type: SpType,
    pub rule: SkillTrigger,
    pub trigger_range: Option<Range>,
    /// Check the listed skill conditions using the skill's range and any custom range.
    pub trigger_conditions: Vec<TriggerCondition>,
    pub trigger_skill_range: Option<Range>,
    pub trigger_custom_range: Option<Range>,
    /// How the skill's heal reaches its target while it is live, when not as the default attack's (the attack it
    /// makes, or its root ability's heal).
    pub heal_flight: Option<crate::heal_flight::HealFlight>,
    /// The skill's ability takes the place of the owner's next attack.
    pub replacement: Option<crate::replacement_skill::Replacement>,
    pub begin_anim: f64,
    pub begin_anim_back: Option<f64>,
    /// Apply `mods` at skill start, before the spell fires.
    pub gains_at_start: bool,
    /// How the cast holds its owner. Unsupported casts return an error.
    pub cast: Result<SkillCast, String>,
    pub trigger_allies: bool,
    pub ally_targets: Option<bool>,
    pub requires_free_summon_tile: bool,
    pub trigger_heal: Option<bool>,
    pub trigger_flying_in_skill_range: bool,
    pub range: Option<Range>,
    /// The range the skill's data gives, which the garrison auras take; `range` may be a kit's own reach.
    pub mode_range: Option<Range>,
    pub range_extend: Option<i32>,
    pub no_range_extend: bool,
    pub target_priority: Option<TargetPriority>,
    pub max_targets: Option<usize>,
    pub duration: f64,
    pub cost: f64,
    pub init_sp: f64,
    pub charges: usize,
    /// How a cast of a charge-up skill empties the SP.
    pub charge_up: Option<crate::skill_cast_state::ChargeUp>,
    pub ammo: usize,
    /// The skill ends with the last round.
    pub ends_with_last_round: bool,
    /// Allow casting during stun or freeze. Silence still prevents casting.
    pub usable_in_abnormal_state: bool,
    /// End the skill on the final round’s attack-finished event.
    pub attack_finished_at: Option<f64>,
    /// That event occurs when the last round lands, regardless of the clip position.
    pub ends_on_landing: bool,
    pub uses_cartridges: bool,
    pub manual: bool,
    pub activate_on_deploy: bool,
    pub no_heal: bool,
    /// Emit only the successful cast event.
    pub cast_event_only: bool,
    pub mods: Mods,
    pub attack: SkillAttack,
    /// Actions at the cast's start.
    pub start: Vec<SkillStart>,
    /// Actions on the skill's spell (at its attack event after the pre-delay, SkillCast::hit).
    pub spell: Vec<SkillStart>,
    pub attack_allies_and_ignore_abnormal: bool,
    pub release_funnel: Option<ReleasedFunnel>,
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
    StatusInRange(HitStatus),
    StatusInGrid {
        status: HitStatus,
        range: Range,
        ground_only: bool,
    },
    SelfStatus(HitStatus),
    /// The owner loses this share of its current HP.
    LoseHp(f64),
    /// A heal-chain attack and, for `duration` seconds, a heal of `heal` x ATK each second on those it healed.
    ChainRecovery {
        duration: f64,
        heal: f64,
    },
    Spirit(SpiritSkill),
}

#[derive(Clone, Copy, Debug)]
pub enum First {
    Immediate,
    AfterInterval,
    After(f64),
}

#[derive(Clone, Copy, Debug)]
pub struct SpiritSkill {
    pub interval: f64,
    pub first: First,
    pub speed: f64,
    pub count: usize,
    pub radius: f64,
    pub arts_scale: f64,
    pub neural_scale: f64,
}

/// The operators with a deck talent (`Talent::RosterPermanent`, `Talent::RosterValue`): it works from the hand too.
pub const DECK_TALENTS: &[&str] = &[
    "char_1023_ghost2",
    "char_1038_whitw2",
    "char_172_svrash",
    "char_197_poca",
    "char_2014_nian",
    "char_218_cuttle",
    "char_222_bpipe",
    "char_249_mlyss",
    "char_263_skadi",
    "char_340_shwaz",
    "char_4228_closur",
];

#[derive(Clone, Debug)]
pub enum Talent {
    TimedAttackSpeed {
        interval: f64,
        first: First,
        step: f64,
        cap: usize,
    },
    Permanent {
        key: String,
        mods: Mods,
    },
    /// Cover matching members of the starting board and hand by character, nation and profession.
    RosterPermanent {
        key: String,
        mods: Mods,
        covers: fn(&str, Option<&str>, &str) -> bool,
        sourced: bool,
        /// How many pieces of the squad it must cover to work at all.
        at_least: usize,
        /// Stack copies from separate holders. Otherwise keep the greatest value.
        adds: bool,
    },
    RosterValue {
        key: &'static str,
        value: f64,
        covers: fn(&str, Option<&str>, &str) -> bool,
    },
    /// Lowest permitted deployment cost. Use the largest applicable limit.
    DeckCostFloor(f64),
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
    BurstDamageScale {
        scale: f64,
    },
    DeathArts {
        delay: f64,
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
            Self::ProtectAura { ratio, resistance } if hp_ratio >= ratio - 1e-9 => {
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
        scale: impl FnOnce() -> f64,
        source_nation: &str,
        target_hp: f64,
        source_hp: f64,
    ) -> f64 {
        if source_nation == "minos" && target_hp <= source_hp {
            scale().max(1.)
        } else {
            1.0
        }
    }

    // Only main attack hits roll critical chance. The caller keeps the result with that damage instance.
    pub fn outgoing_hit(
        &self,
        amount: &mut f64,
        hp_ratio: f64,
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
            Self::LowHpTargetScale { ratio, scale } if hp_ratio < ratio => *amount *= scale,
            _ => {}
        }
        None
    }

    pub fn incoming_hit(&self, damage: DamageType, hp_ratio: f64) -> f64 {
        match *self {
            Self::ReducePhysicalAboveHp { ratio, resistance }
                if damage == DamageType::Phys && hp_ratio + 1e-9 >= ratio =>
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

/// Flags given to a summon at spawn, before or after the flags of its own definition.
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

/// How a skill cast occupies its owner, resolved with the skill's blackboard.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillCast {
    /// The cast enters the skill state, interrupting the normal attack. Without it the skill casts in
    /// place, plays no begin animation and the attack runs on.
    pub switch: bool,
    pub hold: CastHold,
    /// After the cast ability ends the owner stays this long.
    pub escape: f64,
    /// The root ability is ready again when its cast ends.
    pub reset_cd: bool,
    /// When the root ability's spell lands; None only for a skill without cast data.
    pub hit: Option<CastHit>,
    pub targets: SpellTargets,
    /// Seconds of chant before the skill.
    pub chant: f64,
    /// During the root ability's pre-delay the cast keeps the skill state even when its owner cannot
    /// use abilities.
    pub uninterruptible: bool,
    /// A root ability that finds no target at its spell gives the SP back.
    pub recover_sp: bool,
    /// The spell goes off even with no target.
    pub allow_no_target: bool,
    /// SP recovers while the skill is in effect.
    pub sp_while_affecting: bool,
    /// Require a target when the opening animation ends.
    pub recheck: bool,
    /// Check for activation each tick.
    pub on_tick: bool,
    /// Allow casting during the entrance animation.
    pub during_born: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CastHold {
    Instant,
    /// The clip `t` at k = max(0.1, time / t), capped by `max_scale` when that is not negative; a None time is the
    /// owner's attack interval.
    Clip {
        t: f64,
        time: Option<f64>,
        max_scale: f64,
    },
    /// A multi-hit clip that runs at least `min_post` past its last hit (at `last_hit` of the clip).
    ClipMinPost {
        t: f64,
        time: Option<f64>,
        max_scale: f64,
        last_hit: f64,
        min_post: f64,
    },
    /// Seconds; None is the owner's attack interval.
    Time(Option<f64>),
    /// Until the skill ends.
    UntilSkillEnds,
    /// The owner's state machine restarts here, as on a mode switch: the skill state ends with no escape
    /// time.
    Exit,
    Sequence(Vec<CastHold>),
    Parallel(Vec<CastHold>),
    /// The first child to finish ends the group.
    Race(Vec<CastHold>),
}

/// When a cast hold ends: after `seconds`, by leaving SKILL (`exit`, no escape time), or with the skill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoldEnd {
    pub seconds: f64,
    pub exit: bool,
}

impl CastHold {
    /// When the cast ability's hold of the SKILL state ends at this attack interval (infinite: with the skill).
    pub fn end(&self, interval: f64) -> HoldEnd {
        let done = |seconds| HoldEnd {
            seconds,
            exit: false,
        };
        match self {
            CastHold::Instant => done(0.0),
            CastHold::Exit => HoldEnd {
                seconds: 0.0,
                exit: true,
            },
            CastHold::UntilSkillEnds => done(f64::INFINITY),
            CastHold::Clip { t, time, max_scale } => {
                done(scale(*t, *time, *max_scale, interval) * t)
            }
            CastHold::ClipMinPost {
                t,
                time,
                max_scale,
                last_hit,
                min_post,
            } => {
                let k = scale(*t, *time, *max_scale, interval);
                done((k * t).max(k * last_hit + min_post))
            }
            CastHold::Time(time) => done(time.unwrap_or(interval)),
            // children one after another; a child that exits ends the group there
            CastHold::Sequence(parts) => {
                let mut at = 0.0;
                for part in parts {
                    let end = part.end(interval);
                    at += end.seconds;
                    if end.exit {
                        return HoldEnd {
                            seconds: at,
                            exit: true,
                        };
                    }
                }
                done(at)
            }
            // children together: the first exit ends SKILL, else the longest (Race: the shortest) child
            CastHold::Parallel(parts) | CastHold::Race(parts) => {
                let ends: Vec<_> = parts.iter().map(|p| p.end(interval)).collect();
                if let Some(exit) = ends
                    .iter()
                    .filter(|e| e.exit)
                    .map(|e| e.seconds)
                    .reduce(f64::min)
                {
                    return HoldEnd {
                        seconds: exit,
                        exit: true,
                    };
                }
                let pick = if matches!(self, CastHold::Race(_)) {
                    f64::min
                } else {
                    f64::max
                };
                done(ends.iter().map(|e| e.seconds).reduce(pick).unwrap_or(0.0))
            }
        }
    }

    /// Seconds the root ability stays on cooldown past its cast. A clip capped by `max_scale` plays
    /// shorter than the ability's time, but the cooldown started at the cast still runs for all of it.
    pub fn cooldown_past_cast(&self, interval: f64) -> f64 {
        match self {
            CastHold::Clip { time, .. } | CastHold::ClipMinPost { time, .. } => {
                (time.unwrap_or(interval) - self.end(interval).seconds).max(0.0)
            }
            _ => 0.0,
        }
    }
}

/// The clip's playback scale (crate::clip::playback_scale); operators have no slowdown.
fn scale(t: f64, time: Option<f64>, max_scale: f64, interval: f64) -> f64 {
    crate::clip::playback_scale(
        t,
        time,
        (max_scale >= 0.0).then_some(max_scale),
        interval,
        1.0,
    )
}

/// When the root ability's spell comes after its cast starts.
#[derive(Clone, Debug, PartialEq)]
pub enum CastHit {
    /// The first attack event, at `t` of the clip `clip`, played at the cast's scale.
    Event {
        t: f64,
        clip: f64,
        time: Option<f64>,
        max_scale: f64,
    },
    Fixed(f64),
    /// The clip has no hit event: the spell comes when the ability's duration, this hold, runs out.
    AtEnd(CastHold),
    /// A three-part animation's clips send the event `t` seconds in, or the duration (`timeout`) runs out first.
    Within {
        t: f64,
        timeout: CastHold,
    },
    /// The begin clip of a channeling animation hits at `t`, scaled by min(1, D / `ends`) where D is the
    /// duration, or D runs out first.
    Channel {
        t: f64,
        ends: f64,
        timeout: CastHold,
    },
}

impl CastHit {
    /// The same ability playing another clip: (its first attack event, its seconds).
    pub fn with_clip(self, (event, seconds): (f64, f64)) -> Self {
        match self {
            CastHit::Event { time, max_scale, .. } => CastHit::Event {
                t: event,
                clip: seconds,
                time,
                max_scale,
            },
            other => other,
        }
    }

    /// Frames from the cast ability's start to its spell at this attack interval: an event of the clip is passed on
    /// the first frame after it (event_steps_from), a wait runs to the nearest frame.
    pub fn delay(&self, frame: Frame, interval: f64) -> u32 {
        let event = |t: f64, scale: f64| event_steps_from(frame, t as f32, 0., 1. / scale as f32);
        let timeout = |hold: &CastHold| frame.wait(hold.end(interval).seconds as f32);
        match self {
            CastHit::Event {
                t,
                clip,
                time,
                max_scale,
            } => event(*t, scale(*clip, *time, *max_scale, interval)),
            CastHit::Fixed(seconds) if *seconds <= 0. => 0,
            CastHit::Fixed(seconds) => frame.wait(*seconds as f32),
            CastHit::AtEnd(hold) => timeout(hold),
            CastHit::Within { t, timeout: hold } => event(*t, 1.).min(timeout(hold)),
            CastHit::Channel { t, ends, timeout: hold } => {
                event(*t, (hold.end(interval).seconds / ends).min(1.0)).min(timeout(hold))
            }
        }
    }

    /// Seconds the ability's clip plays at this attack interval (None: no clip of its own).
    pub fn swing(&self, interval: f64) -> Option<f64> {
        match self {
            CastHit::Event {
                clip,
                time,
                max_scale,
                ..
            } => Some(clip * scale(*clip, *time, *max_scale, interval)),
            CastHit::Channel { timeout, .. } => Some(timeout.end(interval).seconds),
            _ => None,
        }
    }
}

/// When the spell's ability takes its targets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpellTargets {
    /// Taken at the cast's start; the spell lands on them.
    AtStart,
    /// Taken when the spell comes (for a multi-spell ability, the first spell).
    AtSpell,
    /// Before each spell the list is taken again once its main target is dead. The skill's trigger names that
    /// target at the cast's start; without a trigger the first spell picks it. The skills that use this strike
    /// several times from their own kits, which keep the target there.
    KeepUnlessDead,
}

impl SkillCast {
    /// The cast of `skill` from the built-in cast data. `bb` is the skill blackboard; the level's `duration`
    /// stands in when the blackboard has no "duration".
    pub fn of_skill(
        skill: &str,
        bb: &serde_json::Value,
        duration: f64,
    ) -> Result<SkillCast, String> {
        use crate::skill_cast_state::{CastTime, Chant, Hit, Hold, Lookup, Targets, cast_state};
        let value = |key: &str| {
            bb[key]
                .as_f64()
                .or((key == "duration" && duration > 0.0).then_some(duration))
        };
        let at = |time: &CastTime| -> Result<Option<f64>, String> {
            Ok(match time {
                CastTime::AttackInterval => None,
                CastTime::Fixed(v) => Some(*v),
                CastTime::Blackboard(key) => Some(
                    value(key)
                        .ok_or_else(|| format!("skill {skill}: the data has no {key} value"))?,
                ),
                CastTime::BlackboardOr(key, default) => Some(value(key).unwrap_or(*default)),
            })
        };
        fn go(
            h: &Hold,
            at: &dyn Fn(&CastTime) -> Result<Option<f64>, String>,
        ) -> Result<CastHold, String> {
            let all = |parts: &[Hold]| {
                parts
                    .iter()
                    .map(|p| go(p, at))
                    .collect::<Result<Vec<_>, _>>()
            };
            Ok(match h {
                Hold::Instant => CastHold::Instant,
                Hold::Exit => CastHold::Exit,
                Hold::WhileActive => CastHold::UntilSkillEnds,
                Hold::Clip { t, time, max_scale } => CastHold::Clip {
                    t: *t,
                    time: at(time)?,
                    max_scale: *max_scale,
                },
                Hold::ClipMinPost {
                    t,
                    time,
                    max_scale,
                    last_hit,
                    min_post,
                } => CastHold::ClipMinPost {
                    t: *t,
                    time: at(time)?,
                    max_scale: *max_scale,
                    last_hit: *last_hit,
                    min_post: *min_post,
                },
                Hold::Time(time) => CastHold::Time(at(time)?),
                Hold::Sequence(parts) => CastHold::Sequence(all(parts)?),
                Hold::Parallel(parts) => CastHold::Parallel(all(parts)?),
                Hold::Race(parts) => CastHold::Race(all(parts)?),
            })
        }
        match cast_state(skill) {
            Lookup::Found(state) => Ok(SkillCast {
                switch: state.switch,
                hold: go(&state.hold, &at)?,
                escape: state.escape,
                reset_cd: state.reset_cd,
                hit: match state.hit {
                    Hit::Event {
                        t,
                        clip,
                        time,
                        max_scale,
                    } => Some(CastHit::Event {
                        t,
                        clip,
                        time: at(&time)?,
                        max_scale,
                    }),
                    Hit::Fixed(seconds) => Some(CastHit::Fixed(seconds)),
                    Hit::AtEnd(hold) => Some(CastHit::AtEnd(go(hold, &at)?)),
                    Hit::Within { t, timeout } => Some(CastHit::Within {
                        t,
                        timeout: go(timeout, &at)?,
                    }),
                    Hit::Channel { t, ends, timeout } => Some(CastHit::Channel {
                        t,
                        ends,
                        timeout: go(timeout, &at)?,
                    }),
                    Hit::Unsupported => {
                        return Err(format!(
                            "skill {skill}: this way of casting is not supported"
                        ));
                    }
                },
                targets: match state.targets {
                    Targets::AtStart => SpellTargets::AtStart,
                    Targets::AtSpell | Targets::AtFirstSpell => SpellTargets::AtSpell,
                    Targets::KeepUnlessDead => SpellTargets::KeepUnlessDead,
                },
                chant: match state.chant {
                    Chant::None => 0.0,
                    Chant::Seconds(seconds) => seconds,
                },
                uninterruptible: state.uninterruptible,
                recover_sp: state.recover_sp,
                allow_no_target: state.allow_no_target,
                sp_while_affecting: state.sp_while_affecting,
                recheck: state.recheck,
                on_tick: state.on_tick,
                during_born: Some(state.during_born),
            }),
            Lookup::NoRecord(during_born) => Ok(Self::without_record(during_born)),
            Lookup::Unknown => Err(format!("skill {skill} is not one of this season's skills")),
        }
    }

    /// A skill without cast data casts in place.
    pub fn without_record(during_born: Option<bool>) -> Self {
        Self {
            switch: false,
            hold: CastHold::Instant,
            escape: 0.0,
            reset_cd: false,
            hit: None,
            targets: SpellTargets::AtStart,
            chant: 0.0,
            uninterruptible: false,
            recover_sp: false,
            allow_no_target: true,
            sp_while_affecting: false,
            recheck: false,
            on_tick: false,
            during_born,
        }
    }

    /// The cast holds SKILL for as long as the skill runs.
    pub fn holds_with_skill(&self) -> bool {
        self.hold.end(1.0).seconds.is_infinite()
    }
}

impl SkillContent {
    pub fn casts_on_tick(&self) -> bool {
        !self.manual && self.replacement.is_none() && self.cast.as_ref().is_ok_and(|cast| cast.on_tick)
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
