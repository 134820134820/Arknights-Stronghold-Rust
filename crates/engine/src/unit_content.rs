pub use simcore_model::unit_content::*;

use crate::engine::Battle;
use simcore_model::state::ContentState;
use std::{any::Any, sync::Arc};

pub use simcore_season::field::{UnitRecord, UnitRow};

pub type LoadUnit = fn(&UnitRecord, &str) -> Result<UnitContent, String>;

/// A fight's own copy of a row's kit; the row is read the first time any fight fields it. `usage` is the unit's part:
/// "full" for a chess piece, "none" for a token, "map" for a unit placed by the map or a bond.
pub fn unit_content(load: LoadUnit, row: &UnitRow, usage: &str) -> Result<UnitContent, String> {
    let slot = ["full", "none", "map"]
        .iter()
        .position(|u| *u == usage)
        .ok_or_else(|| format!("unit content mode {usage}"))?;
    row.loaded(slot, || load(&row.record(), usage)).clone()
}

#[derive(Clone, Copy, Debug)]
pub enum AttackCheck {
    /// Before moving enemies (attack commitment) or acquiring targets for a ready attack.
    Ready,
    /// After a just-opened skill, which may replace the normal attack with its opening action.
    AfterSkill,
    /// A candidate for the effective attack, including a retained pre-move target.
    Target(usize),
    /// A locked target checked right before the attack.
    LockedTarget(usize),
}

#[derive(Clone, Debug)]
pub struct UnitContent {
    pub id: String,
    pub character_id: String,
    pub deployment_position: Option<DeploymentPosition>,
    /// A melee operator that may also stand on ranged tiles.
    pub place_on_ranged: bool,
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
    pub kit_config: Option<Arc<dyn Any + Send + Sync>>,
    pub init_actor_state: Option<fn(&mut ContentState)>,
    pub on_landing: Option<fn(&mut Battle, crate::engine::Landing)>,
    /// Register listeners when this actor's kit is set up, once per actor identity.
    pub install_owned_hooks: Option<fn(&mut Battle, usize)>,
    pub initial_token_flags: TokenSpawnFlags,
    pub uses_ground_path_tiles: bool,
    pub terrain_immune: bool,
    pub elemental_hit_immune: bool,
    pub board_token:
        Option<fn(&UnitContent, &mut UnitContent, &serde_json::Value) -> Result<bool, String>>,
    /// A temporary attack mode on a passive skill can expire before the skill does.
    pub skill_attack_mode: Option<fn(&crate::engine::Actor) -> bool>,
    pub mode_auras: &'static [&'static str],
    pub after_reload: Option<fn(&ContentState) -> bool>,
    pub attack_condition: Option<fn(&Battle, usize, AttackCheck) -> bool>,
    /// The part of the skill's cast trigger over state the kit holds (simcore_model::skill_cast_trigger
    /// CastTarget::Kit, KitAnd): whether it finds its targets now.
    pub kit_trigger: Option<fn(&Battle, usize) -> bool>,
    pub skill_attachment: Option<fn(&mut Battle, usize, usize)>,
    pub funnel_attachment: Option<fn(&mut Battle, usize, usize)>,
    /// A base attack profile can read source state when the hits resolve.
    pub attack_hit_count: Option<fn(&ContentState, usize) -> usize>,
    /// The chance, read as an attack starts, that a talent replaces it by a double attack whose second strike the
    /// kit makes (Profile::two_hit_chance: one the engine makes).
    pub double_attack_chance: Option<fn(&crate::engine::Actor) -> f64>,
    pub store_energy: Option<fn(&mut Battle, usize) -> bool>,
    pub trait_attack_speed: Option<f64>,
    pub sp_recovery_condition: Option<fn(&ContentState) -> bool>,
    // Multipliers apply after temporary buffs, in stat recomputation order.
    pub cultivate_atk: f64,
    pub cultivate_def: f64,
    pub cultivate_hp: f64,
    /// Seconds of wind-up for a timed normal attack.
    /// With no wind-up the strike is immediate.
    pub attack_windup: Option<Arc<AttackWindup>>,
}

impl UnitContent {
    /// Whether a deck talent's selector takes this piece.
    pub fn is_covered(&self, covers: fn(&str, Option<&str>, &str) -> bool) -> bool {
        covers(&self.character_id, Some(&self.nation), &self.profession)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum WindupAction {
    Strike(PreparedAttack),
    Owner(fn(&mut Battle, usize)),
}

/// An operator's attack between its cast start and its strike: the targets are the actor's `swing`.
#[derive(Clone, Copy, Debug)]
pub struct Windup {
    pub melee: bool,
    /// The strike uses the attack profile selected when the cast began.
    /// Target-changing effects run before the targets are locked.
    pub action: WindupAction,
    /// When true, end the pre-cast wait early if every locked target dies.
    pub interrupt: bool,
    /// How to resolve the attack if the target is gone at the hit frame.
    pub no_target: bool,
    /// The actor's deployment (`seq`) the cast belongs to.
    pub seq: u32,
    /// When this attack selects its targets.
    pub select: u8,
    pub aim: simcore_model::wave_content::Retarget,
    /// A three-part attack's playback: the record, the cast's tick and interval, the begin's frames, the
    /// oneshot's speed and the animation time it had reached by `anim_tick`.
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
    /// Delays of the hits after the first, counted from the same animation start.
    pub follow: simcore_model::wave_content::FollowTiming,
    pub profile: crate::engine::hooks::StrikeProfile,
    pub impacts: [crate::engine::UnitImpact; 2],
    pub is_skill: bool,
    pub skill_live: bool,
    /// The attack strikes twice by the unit's talent.
    pub double: bool,
    /// Where an attack whose input target is gone goes off all the same (Retarget::Around, Retarget::Point).
    pub point: Option<(f64, f64)>,
    pub(crate) reselect: Option<(simcore_model::wave_content::Retarget, Option<(usize, u32)>)>,
}

/// Definition `attackWindup`: the default mode's attack and, per skill that
/// changes it, the attack it makes while active (None: that state has no attack).
#[derive(Clone, Debug, Default)]
pub struct AttackWindup {
    pub melee: Option<simcore_model::wave_content::AttackTiming>,
    pub default: Option<simcore_model::wave_content::AttackTiming>,
    pub skills: Vec<(String, Option<simcore_model::wave_content::AttackTiming>)>,
    /// The attack of each other mode the unit can stand in, by mode index.
    pub modes: Vec<(usize, simcore_model::wave_content::AttackTiming)>,
    pub combat: Option<simcore_model::wave_content::AttackTiming>,
    pub skill_combat: Option<simcore_model::wave_content::AttackTiming>,
    pub mode_combat: Vec<(usize, simcore_model::wave_content::AttackTiming)>,
    /// The carried skill plays another clip for its attack on an ally, and for its action on the unit itself.
    pub skill_heal: Option<simcore_model::wave_content::AttackTiming>,
    pub skill_owner: Option<simcore_model::wave_content::AttackTiming>,
    /// The clip of the attack a talent makes strike twice, by default and under the carried skill.
    pub double: Option<simcore_model::wave_content::AttackTiming>,
    pub skill_double: Option<simcore_model::wave_content::AttackTiming>,
    /// Some state above, the default mode or a skill, has no attack.
    pub some_state_idle: bool,
}
