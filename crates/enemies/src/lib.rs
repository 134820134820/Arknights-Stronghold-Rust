use serde_json::{Value, json};
use simcore_engine::engine::{
    Actor, AttackPath, Battle, Buff, CLIP_FRAME, DamageEvent, DeathReason, EnemyAttackProfile,
    Flag, Grant, WaveChildSpawn, WaveRegistry, WaveSchedule, WaveTimer, cast_turns,
    hooks::{ON_CHANGE, Watch},
};
use simcore_model::{
    json::num,
    wave_content::{EnemyAbility, Frame, event_steps_from, finite_or},
};

use simcore_model::combat::{DamageType, Status};
type BattleHook = fn(&mut Battle, usize, &EnemyAbility);
type WaveDeath = fn(&mut Battle, usize, &EnemyAbility, Option<usize>);
type ActorHook = fn(&mut Actor, &EnemyAbility);
type DamageHook = fn(&mut Battle, usize, usize, &EnemyAbility);
type AfterAttack = fn(&mut Battle, usize, &EnemyAbility, &[(usize, u32)]);
type HitEvent = fn(&mut Battle, usize, usize, &EnemyAbility, &mut DamageEvent);

struct Hooks {
    incoming:
        Option<fn(&mut Battle, usize, &EnemyAbility, &mut simcore_engine::engine::DamageEvent)>,
    spawn: Option<BattleHook>,
    tick: Option<BattleHook>,
    tick_hidden: bool,
    before_tick: Option<ActorHook>,
    death: Option<WaveDeath>,
    companion_death: Option<simcore_engine::engine::CompanionDeath>,
    blocked: Option<DamageHook>,
    status_applied: Option<fn(&mut Battle, usize, &EnemyAbility, Status)>,
    before_attack: Option<BattleHook>,
    /// The attack's own selector, run as the attack begins.
    lock_targets: Option<fn(&mut Battle, usize, &EnemyAbility, &mut Vec<usize>)>,
    /// At the strike, on the locked targets that remain.
    prepare_strike: Option<
        fn(
            &mut Battle,
            usize,
            &EnemyAbility,
            &mut Vec<usize>,
            &mut simcore_engine::engine::hooks::StrikeProfile,
        ),
    >,
    attack_turn: Option<fn(&mut Battle, usize, &EnemyAbility, bool) -> Option<f64>>,
    dealt: Option<fn(&mut Battle, usize, usize, &EnemyAbility, &DamageEvent, f64)>,
    taken: Option<fn(&mut Battle, usize, &EnemyAbility, &DamageEvent, f64)>,
    attack_profile: Option<fn(&Actor, &EnemyAbility) -> EnemyAttackProfile>,
    after_attack: Option<AfterAttack>,
    buff_tick: Option<fn(&mut Battle, usize, &EnemyAbility, &str)>,
    buff_expired: Option<fn(&mut Battle, usize, &EnemyAbility, &str)>,
    hit_out: Option<HitEvent>,
    prevent_death: Option<fn(&mut Battle, usize, &EnemyAbility) -> bool>,
    requires_child: bool,
    supports_child: bool,
}

impl Hooks {
    const EMPTY: Self = Self {
        incoming: None,
        spawn: None,
        tick: None,
        tick_hidden: false,
        before_tick: None,
        death: None,
        companion_death: None,
        blocked: None,
        status_applied: None,
        before_attack: None,
        lock_targets: None,
        prepare_strike: None,
        attack_turn: None,
        dealt: None,
        taken: None,
        attack_profile: None,
        after_attack: None,
        buff_tick: None,
        buff_expired: None,
        hit_out: None,
        prevent_death: None,
        requires_child: false,
        supports_child: false,
    };
}

#[derive(Debug)]
struct StatusRejection(fn(&Actor, Status) -> bool);

// Cancels every status that `reject` accepts before it is applied.
fn install_status_rejection(
    battle: &mut Battle,
    enemy: usize,
    priority: i32,
    reject: fn(&Actor, Status) -> bool,
) {
    battle
        .actor_mut(enemy)
        .content_mut()
        .insert(StatusRejection(reject));
    battle.hooks_mut().on_before_status.on_owned(
        enemy,
        priority,
        false,
        |battle, _, target, event| {
            if battle.hook_owner() == Some(target) {
                let actor = &battle.actors()[target];
                if let Some(rejection) = actor.content().get::<StatusRejection>() {
                    event.cancel |= (rejection.0)(actor, event.status);
                }
            }
        },
    );
}

// Runs `check` whenever damage, healing or elemental damage is applied to the enemy.
// Damage that skips hit events changes HP without running it.
fn install_modifier_check(b: &mut Battle, i: usize, ability: &EnemyAbility, check: BattleHook) {
    let ability = ability.clone();
    b.hooks_mut()
        .on_modifier_applied
        .on_owned(i, 0, false, move |b, _, _, target, _, _| {
            if target == i {
                check(b, i, &ability);
            }
        });
}

struct AbilityInput<'a> {
    key: &'a str,
    record: &'a Value,
    overrides: &'a Value,
    /// Set when a value the ability needs is missing: the enemy is then reported
    /// unsupported (enemy_for_spawn).
    missing: &'a std::cell::Cell<bool>,
}

impl AbilityInput<'_> {
    fn skill(&self, key: &str) -> &Value {
        match self.overrides["skills"]
            .as_array()
            .or_else(|| self.record["skills"].as_array())
        {
            Some(skills) => skills
                .iter()
                .rev()
                .find(|s| s["prefabKey"] == key)
                .unwrap_or(&Value::Null),
            None => &self.record["skill"],
        }
    }
    /// The skill `key` together with its family (family.rs).
    fn enemy_skill(&self, key: &str) -> family::EnemySkill {
        family::EnemySkill::read(self.key, key, self.skill(key).clone())
    }
    fn talent(&self, key: &str) -> Option<f64> {
        simcore_model::json::number(
            self.overrides["talents"]["bb"]
                .get(key)
                .unwrap_or(&self.record["talent"][key]),
        )
    }

    fn talent_or(&self, key: &str, fallback: f64) -> f64 {
        self.talent(key).unwrap_or(fallback)
    }

    /// A talent value the ability cannot work without.
    fn talent_need(&self, key: &str) -> f64 {
        self.talent(key).unwrap_or_else(|| {
            self.missing.set(true);
            f64::NAN
        })
    }

    /// A blackboard value of skill `skill` the ability cannot work without.
    fn skill_need(&self, skill: &str, key: &str) -> f64 {
        simcore_model::json::number(&self.skill(skill)["bb"][key]).unwrap_or_else(|| {
            self.missing.set(true);
            f64::NAN
        })
    }
}

struct Registration {
    kind: &'static str,
    read: fn(AbilityInput<'_>, usize) -> EnemyAbility,
    hooks: Hooks,
    traits: traits::Read,
}

macro_rules! register_abilities {
    ($($module:ident => $kind:literal $traits:expr;)+) => {
        const ABILITIES: &[Registration] = &[
            $(Registration {
                kind: $kind,
                read: |input, slot| EnemyAbility::new(slot, $module::read(input)),
                hooks: $module::HOOKS,
                traits: {
                    #[allow(unused_imports)]
                    use traits::words::*;
                    $traits
                },
            },)+
        ];
    };
}

mod family;
mod helpers;
mod skill_slots;
mod skill_sp;
mod skill_turn;
pub mod traits;
use skill_slots::{
    any_cast_running, begin_skill, begin_skill_cast, cast_live, cast_running, cast_serial,
    detach_skill, finish_skill_cast, hold_during_cast, interrupt_casts, on_skill_event,
    reset_main_attack_at_cast_end, set_skill_timer, skill_casting, skill_ready, skill_timer,
    skill_timer_out, stun_immune_cast, switch_mode, tick_mode_skill, tick_skill,
};

include!(concat!(env!("OUT_DIR"), "/abilities.rs"));

pub use golden_echo::{KEY as GOLDEN_ECHO, record as golden_echo_record};

/// The registration, with its slot, of enemy `key`'s ability.
fn registration(key: &str, record: &Value) -> Option<(usize, &'static Registration)> {
    let kind = if record.is_null() {
        // An enemy without a pack record is looked up by its own key.
        key.strip_prefix("enemy_")?;
        key
    } else {
        record["kind"].as_str()?
    };
    ABILITIES.iter().enumerate().find(|(_, a)| a.kind == kind)
}

fn read_ability(
    key: &str,
    record: &Value,
    overrides: &Value,
) -> Option<EnemyAbility> {
    let (slot, registration) = registration(key, record)?;
    let missing = std::cell::Cell::new(false);
    let ability = (registration.read)(
        AbilityInput {
            key,
            record,
            overrides,
            missing: &missing,
        },
        slot,
    );
    (!missing.get()).then_some(ability)
}

fn hooks(ability: &EnemyAbility) -> &'static Hooks {
    &ABILITIES[ability.slot()].hooks
}

pub const REGISTRY: WaveRegistry = WaveRegistry {
    read_ability,
    incoming: |b, i, a, d| {
        if let Some(f) = hooks(a).incoming {
            f(b, i, a, d);
        }
    },
    spawn: |battle, i, ability| {
        if let Some(run) = hooks(ability).spawn {
            run(battle, i, ability);
        }
    },
    schedule: |key, ability| {
        let kit = hooks(ability);
        WaveSchedule {
            before_tick: kit.before_tick,
            tick: kit.tick,
            tick_hidden: kit.tick_hidden,
            attack_turn: kit.attack_turn,
            attack_profile: kit.attack_profile,
            empty_attack: skill_turn::empty_attack(key),
        }
    },
    companion_death: |a| hooks(a).companion_death,
    death: |b, i, ability, killer| {
        if let Some(run) = hooks(ability).death {
            run(b, i, ability, killer);
        }
    },
    taken: |b, i, ability, event, amount| {
        if let Some(run) = hooks(ability).taken {
            run(b, i, ability, event, amount);
        }
    },
    dealt: |b, i, j, ability, event, amount| {
        if let Some(run) = hooks(ability).dealt {
            run(b, i, j, ability, event, amount);
        }
    },
    status_applied: |battle, i, ability, status| {
        if let Some(run) = hooks(ability).status_applied {
            run(battle, i, ability, status);
        }
    },
    blocked: |b, i, blocker, a| {
        if let Some(run) = hooks(a).blocked {
            run(b, i, blocker, a)
        }
    },
    lock_targets: |b, i, ability, targets| {
        if let Some(run) = hooks(ability).lock_targets {
            run(b, i, ability, targets);
        }
    },
    before_attack: |b, i, ability, targets, profile| {
        if let Some(run) = hooks(ability).prepare_strike {
            run(b, i, ability, targets, profile);
        }
        if let Some(run) = hooks(ability).before_attack {
            run(b, i, ability);
        }
    },
    after_attack: |b, i, ability, target| {
        hooks(ability)
            .after_attack
            .map_or((), |run| run(b, i, ability, target))
    },
    has_buff_callbacks: |a| hooks(a).buff_tick.is_some() || hooks(a).buff_expired.is_some(),
    buff_tick: |b, i, a, key| {
        if let Some(f) = hooks(a).buff_tick {
            f(b, i, a, key);
        }
    },
    buff_expired: |b, i, a, key| {
        if let Some(f) = hooks(a).buff_expired {
            f(b, i, a, key);
        }
    },
    hit_out: |b, i, j, ability, event| {
        if let Some(run) = hooks(ability).hit_out {
            run(b, i, j, ability, event);
        }
    },
    prevent_death: |b, i, ability| {
        hooks(ability)
            .prevent_death
            .is_some_and(|run| run(b, i, ability))
    },
    requires_child: |ability| hooks(ability).requires_child,
    supports_child: |ability| hooks(ability).supports_child,
};

#[derive(Debug, Default)]
struct PulseElapsed(f64);

fn half_second_pulse(source: &mut Actor) -> bool {
    let dt = source.dt();
    let elapsed = &mut source.content_mut().get_or_default::<PulseElapsed>().0;
    *elapsed += dt;
    if *elapsed < 0.5 - 1e-9 {
        return false;
    }
    *elapsed -= 0.5;
    true
}

fn start_rebirth(
    battle: &mut Battle,
    i: usize,
    duration: f64,
    ticker: Option<simcore_engine::engine::BuffTicker>,
) {
    battle.actor_mut(i).clear_unbalance();
    battle.cleanse_enemy_rebirth(i);
    let actor = battle.actor_mut(i);
    actor.set_enemy_hp(1.);
    if duration > 0. {
        let mut buff = Buff::new("ab:reborn", Value::Null);
        buff.left = duration;
        buff.ticker = ticker;
        buff.persist = true;
        buff.flags = json!({
            "invulnerable": true, "untargetable": true, "unblockable": true,
            "noMove": true, "stun": true
        });
        actor.put(buff);
    }
}

/// Target selection radius of an enemy skill: the skill's `range_radius`, or else the enemy's own range
/// radius, multiplied by `origin` when the range is `scaleble`. Targets count by their body (circle
/// overlap).
fn skill_select_radius(skill: &Value, actor: &Actor, origin: f64, scaleble: bool) -> f64 {
    let range = || {
        actor
            .enemy_definition()
            .expect("an enemy skill on a non-enemy")
            .range_radius
    };
    let radius = simcore_model::json::number(&skill["bb"]["range_radius"]).unwrap_or_else(range);
    if scaleble { radius * origin } else { radius }
}

/// Whether the enemy can cast `skill` now: alive, shown, not stunned, being born or displaced, and not
/// silenced unless the skill ignores silence (family.rs).
fn can_cast_skill(a: &Actor, now: f64, skill: &str) -> bool {
    a.can_cast_enemy_skill(now, false)
        && !(a.flag(Flag::Silence) && family::silenceable(a.key(), skill))
}

/// The slow factor on the enemy's clips (1: none).
fn slow_down(a: &Actor) -> f64 {
    a.slow_down()
}

/// How long one cast of an enemy skill lasts. The cast waits for its attack event and then for the rest
/// of this time. A slow stretches both clip kinds: `Clip` plays at the slowed rate, and `AttackSpeed`
/// may exceed its `max_scale`, up to that over the rate but at most 2.5. Length and events are fixed as
/// the cast starts.
#[derive(Clone, Copy, Debug)]
enum Cast {
    /// Follows attack speed: the clip is stretched by s = max(attack interval / clip, 0.1), at most
    /// `max_scale` (None: no cap), and the cast lasts s × clip.
    AttackSpeed { clip: f64, max_scale: Option<f64> },
    /// Lasts as long as its animation clip.
    Clip(f64),
    /// A fixed number of seconds, whatever the attack speed or slow.
    Specified(f64),
}

impl Cast {
    fn seconds(self, actor: &Actor) -> f64 {
        match self {
            Cast::AttackSpeed { clip, .. } | Cast::Clip(clip) => clip * self.scale(actor),
            Cast::Specified(seconds) => seconds,
        }
    }

    /// The clip's playback scale (simcore_model::clip::playback_scale). The attack event moves with it.
    /// `Cast::Clip` runs on its own length.
    fn scale(self, actor: &Actor) -> f64 {
        use simcore_model::clip::playback_scale;
        match self {
            Cast::AttackSpeed { clip, max_scale } => {
                playback_scale(clip, None, max_scale, actor.interval(), slow_down(actor))
            }
            Cast::Clip(clip) => {
                playback_scale(clip, Some(clip), None, actor.interval(), slow_down(actor))
            }
            Cast::Specified(_) => 1.,
        }
    }

    /// When the event at `t` seconds of the unscaled clip comes in the cast: on the first frame after it.
    /// The skill's effect follows that event.
    fn at(self, actor: &Actor, t: f64) -> f64 {
        event_delay(actor.frame(), t, self.scale(actor))
    }
}

/// When a clip stretched by `scale` has passed its event at `t`: on the first frame after it.
fn event_delay(frame: Frame, t: f64, scale: f64) -> f64 {
    f64::from(event_steps_from(frame, t as f32, 0., 1. / scale as f32)) * frame.seconds
}

/// A cast of one of the enemy's skills in progress (skill_slots.rs keeps one per skill).
#[derive(Debug)]
struct SkillCast {
    left: f64,
    cooldown: f64,
    /// Some: the main attack's cooldown restarts when the cast ends. The value tells whether that reset
    /// waits for the first period.
    reset_main: Option<bool>,
    unbalance_until: f64,
    /// When the enemy's latest palsy interruption ends, as of the cast's start: a later one interrupts the cast.
    palsying_until: f64,
    stun_immune: bool,
}

impl SkillCast {
    /// A cast is interrupted by death, disappearing, stun, sleep, freeze, levitation, or a push or pull.
    /// Silence, disarm, fear, losing the target, and being blocked or released do not interrupt it.
    /// `stun_immune` ignores the plain stun only.
    fn interrupted(&self, a: &Actor) -> bool {
        let stunned = if self.stun_immune {
            a.flag(Flag::Freeze) || a.flag(Flag::Levitate) || a.flag(Flag::Sleep)
        } else {
            a.flag(Flag::Stun)
        };
        !a.is_alive()
            || a.is_hidden()
            || stunned
            || a.unbalance_until() > self.unbalance_until + 1e-9
            || a.palsying_until() > self.palsying_until + 1e-9
    }
}

// Position after the last movement, used to detect displacement; portal transitions do not count.
#[derive(Debug, Default)]
struct PreviousPosition(Option<(f64, f64, bool)>);

fn displaced(actor: &mut Actor) -> Option<(f64, f64, f64)> {
    let (x, y) = actor.position();
    let hidden = actor.is_hidden();
    let (px, py, was_hidden) = actor
        .content_mut()
        .get_or_default::<PreviousPosition>()
        .0
        .replace((x, y, hidden))?;
    let (dx, dy) = (x - px, y - py);
    let distance = simcore_model::math::hypot(dx, dy);
    (!hidden
        && !was_hidden
        && distance - (actor.movement_speed() * 0.5 * actor.dt() * 1.5 + 0.001) > 0.05)
        .then_some((dx, dy, distance))
}

mod blink_state;
mod channel;
mod pollution;
#[cfg(test)]
mod tests;
