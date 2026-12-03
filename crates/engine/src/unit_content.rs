pub use simcore_model::unit_content::*;

use crate::engine::Battle;
use simcore_model::state::ContentState;
use std::{any::Any, rc::Rc};

#[derive(Clone, Copy, Debug)]
pub enum AttackCheck {
    /// Before moving enemies (attack commitment) or acquiring targets for a ready attack.
    Ready,
    /// After a just-opened skill, which may replace the normal attack with its opening action.
    AfterSkill,
    /// A candidate for the effective attack, including a retained pre-move target.
    Target(usize),
    /// A locked target being reviewed by an authored beforeAttack listener.
    LockedTarget(usize),
}

#[derive(Clone, Debug)]
pub struct UnitContent {
    pub id: String,
    pub character_id: String,
    pub deployment_position: Option<DeploymentPosition>,
    pub tier: u32,
    pub profession: String,
    pub nation: String,
    pub student: bool,
    pub stats: UnitStats,
    pub range: Range,
    pub profile: AttackProfile,
    pub skill: Option<SkillContent>,
    pub talents: Vec<Talent>,
    pub immune: Vec<StatusImmunity>,
    pub kit_config: Option<Rc<dyn Any>>,
    pub init_actor_state: Option<fn(&mut ContentState)>,
    /// Register listeners when this actor's kit is set up, once per actor identity.
    pub install_owned_hooks: Option<fn(&mut Battle, usize)>,
    pub initial_token_flags: TokenSpawnFlags,
    pub uses_ground_path_tiles: bool,
    pub terrain_immune: bool,
    pub elemental_hit_immune: bool,
    pub board_token:
        Option<fn(&UnitContent, &mut UnitContent, &serde_json::Value) -> Result<bool, String>>,
    pub attack_condition: Option<fn(&Battle, usize, AttackCheck) -> bool>,
    /// A base attack profile can read source state when the hits resolve.
    pub attack_hit_count: Option<fn(&ContentState, usize) -> usize>,
    pub store_energy: Option<fn(&mut Battle, usize) -> bool>,
    pub trait_attack_speed: Option<f64>,
    pub sp_recovery_condition: Option<fn(&ContentState) -> bool>,
    // Multipliers apply after temporary buffs, in stat recomputation order.
    pub cultivate_atk: f64,
    pub cultivate_def: f64,
    pub cultivate_hp: f64,
    pub attack_windup: Option<Rc<AttackWindup>>,
}

#[derive(Clone, Copy, Debug)]
pub struct Windup {
    pub melee: bool,
    /// What the attack hooks made of this attack at its cast start (AttackState._StartAttack: OnBeforeAttack runs
    /// before the targets are taken and CastToTarget): the strike uses it as it is.
    pub prepared: PreparedAttack,
    /// `_interuptIfTargetDead`: the wait ends once every locked target is dead.
    pub interrupt: bool,
    /// The actor's deployment (`seq`) the cast belongs to.
    pub seq: u32,
    /// The record's `_selectTargetTiming` (AttackTiming::select).
    pub select: u8,
    pub three: Option<ThreePlayback>,
}

#[derive(Clone, Copy, Debug)]
pub struct ThreePlayback {
    pub timing: simcore_model::wave_content::AttackTiming,
    pub cast_tick: u32,
    pub iv: f64,
    pub fb: u32,
    pub timeout: u32,
    pub speed: f32,
    pub anim: f32,
    pub anim_tick: u32,
}

/// An operator attack's profile after the attack hooks (`on_before_attack`), with what the strike reads from the unit's
/// state as it was then: the impacts and whether a skill's attack was on.
#[derive(Clone, Copy, Debug)]
pub struct PreparedAttack {
    pub profile: crate::engine::hooks::StrikeProfile,
    pub impacts: [crate::engine::UnitImpact; 2],
    pub is_skill: bool,
    pub skill_live: bool,
}

#[derive(Clone, Debug, Default)]
pub struct AttackWindup {
    pub default: Option<simcore_model::wave_content::AttackTiming>,
    pub skills: Vec<(String, Option<simcore_model::wave_content::AttackTiming>)>,
}
