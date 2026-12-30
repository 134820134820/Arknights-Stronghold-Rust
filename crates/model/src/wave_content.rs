use crate::combat::{DamageType, Projectile, StatusImmunity, Throw};
use serde_json::Value;
use std::{
    any::Any,
    collections::HashMap,
    fmt::Debug,
    sync::{Arc, RwLock},
};

trait AbilityConfig: Any + Debug + Send + Sync {
    fn copy(&self) -> Arc<dyn AbilityConfig>;
}
impl<T: Any + Debug + Clone + Send + Sync> AbilityConfig for T {
    fn copy(&self) -> Arc<dyn AbilityConfig> {
        Arc::new(self.clone())
    }
}

/// A crate-defined ability bound to its registration once during argument decoding.
#[derive(Clone, Debug)]
pub struct EnemyAbility {
    slot: usize,
    config: Arc<dyn AbilityConfig>,
}

impl EnemyAbility {
    pub fn new<T: Any + Debug + Clone + Send + Sync>(slot: usize, config: T) -> Self {
        Self {
            slot,
            config: Arc::new(config),
        }
    }

    pub fn slot(&self) -> usize {
        self.slot
    }

    pub fn config<T: Any>(&self) -> Option<&T> {
        (self.config.as_ref() as &dyn Any).downcast_ref()
    }
}

pub type AbilityReader = fn(&str, &Value, &Value) -> Option<EnemyAbility>;

#[derive(Clone, Copy, Debug)]
pub struct AttackAnim {
    pub dur: f64,
    pub hit: Option<f64>,
}

/// Timing for an enemy's normal attack includes
/// clip length, playback speed, strike time, delay
/// and scale limit. A negative maximum means uncapped
/// scaling. A record may interrupt on target
/// death or use different timing when facing away.
#[derive(Clone, Copy, Debug)]
pub struct AttackTiming {
    pub t: f64,
    pub s: f64,
    pub event: Option<f64>,
    /// Later attack events in the clip. Fixed-interval shots can exceed this count.
    pub follow: [Option<f64>; 2],
    /// Multi-hit attacks can wait a scaled duration between hits.
    pub trigger_delta: Option<(f64, usize)>,
    /// Alternate character mode with the same clip timing and a multi-spell attack.
    pub mode_volley: Option<(usize, f64, usize)>,
    /// The clip plays at its own speed, whatever the attack interval.
    pub from_animation: bool,
    /// The cast lasts the whole interval: an ability without a clip of its own, and one shown by a three-part
    /// clip that only shortens its begin and end to fit.
    pub whole_interval: bool,
    pub wait: bool,
    pub max_scale: f64,
    pub pre_delay: f64,
    pub min_post_delay: f64,
    pub cycle: bool,
    pub interrupt: bool,
    pub back: Option<(f64, Option<f64>)>,
    /// The clip of an attack made facing down, when it plays otherwise.
    pub down: Option<(f64, Option<f64>)>,
    /// The attack listens to the loop its skill plays under it.
    pub channel: Option<Channel>,
    /// A random group: (event, weight) of each clip it may play.
    pub pick: [Option<(f64, f64)>; 3],
    /// Mode zero keeps the original targets. Modes one
    /// and three select again before the strike. Mode two
    /// reselects only when all original targets are dead.
    pub select: u8,
    /// Whom an attack that selects at the strike takes then.
    pub aim: Retarget,
    /// Timing for the strike segment of an attack
    /// with separate opening and ending segments.
    pub three: Option<ThreePart>,
    /// Alternate opening of the first shot after a reload.
    pub reload: Option<ThreePart>,
    /// Whether the owner's slowdown stretches the clip.
    pub slowed: bool,
    /// The clip (length, strike) after the first attack of a stay in the attack state.
    pub later: Option<(f64, f64)>,
    /// The attack is a group that casts one of several abilities. Its cooldown keeps a remainder below half a frame.
    pub group: bool,
    /// Projectile ID for the attack, if present.
    pub projectile: Option<Projectile>,
    pub bound: bool,
    /// Wait for the last projectile to finish.
    pub shot_wait: ShotWait,
    /// Complete the cast even if the last target disappears.
    pub no_target: bool,
    /// Use a melee attack while blocking.
    pub close: bool,
}

/// Whether the cast waits for the projectile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShotWait {
    #[default]
    No,
    /// Interrupting the cast removes the projectiles.
    Clear,
    /// Projectiles keep flying after an interruption.
    Keep,
}

/// Target selection at release. The input target is the first target found at cast start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Retarget {
    /// A new search of the attack's own selector.
    #[default]
    Search,
    /// Reserve the last slot for the original target while it lives.
    Keep,
    /// The input target alone.
    Input,
    /// Those around the input target, even when it is dead.
    Around,
    Point,
}

/// The loop a channelled skill plays from its cast on, after an opening of `begin` seconds: every `t` seconds
/// its event at `event` goes to whichever attack is waiting for one.
#[derive(Clone, Copy, Debug)]
pub struct Channel {
    pub begin: f64,
    pub t: f64,
    pub event: f64,
}

impl Channel {
    /// Ticks from `elapsed` ticks into the skill to the loop's next event.
    fn next_event(self, frame: Frame, elapsed: u32) -> u32 {
        let begin = frame.round(self.begin as f32);
        (0..)
            .map(|n| begin + event_steps(frame, (self.event + f64::from(n) * self.t) as f32, 1.))
            .find(|&tick| tick > elapsed)
            .map_or(0, |tick| tick - elapsed)
    }
}

/// Opening and ending segments of a three-part attack.
#[derive(Clone, Copy, Debug)]
pub struct ThreePart {
    /// Duration of the opening motion, or zero when skipped.
    pub begin: f64,
    /// Play the opening motion only on the first attack of a continuous attack sequence.
    pub first_only: bool,
    /// Duration of the finishing motion.
    pub end: f64,
    /// Minimum attack animation speed, with a negative value indicating no minimum.
    pub min_scale: f64,
    /// Whether a longer attack interval immediately slows the segment already playing.
    pub fix_slow: bool,
}

/// One frame of a battle: 1/30 s, or 0.05 s in a leader fight. Cooldowns, waits and animations all move by it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub seconds: f64,
    /// The frame as a fixed-point value converted to float, which waits and animation time are counted in.
    pub single: f32,
}

impl Frame {
    pub const FIELD: Self = Self {
        seconds: 1. / 30.,
        #[allow(clippy::excessive_precision)]
        single: 0.033_333_301_5,
    };
    pub const LEADER: Self = Self {
        seconds: 0.05,
        single: 0.05,
    };

    /// Leader battles outside the introductory mode use a longer frame.
    pub fn of(leader_fight: bool, mode: &str) -> Self {
        if leader_fight && mode != "mode_training_2" {
            Self::LEADER
        } else {
            Self::FIELD
        }
    }

    /// Round waits to the nearest frame, ties to even, with a minimum of one frame.
    pub fn wait(self, seconds: f32) -> u32 {
        self.round(seconds).max(1)
    }

    fn round(self, seconds: f32) -> u32 {
        (seconds / self.single).round_ties_even() as u32
    }
}

impl Default for Frame {
    fn default() -> Self {
        Self::FIELD
    }
}

/// Delay from the first strike. Fixed waits round each gap separately.
#[derive(Clone, Copy, Debug, Default)]
pub enum FollowTiming {
    #[default]
    Single,
    Events([u32; 2]),
    Interval {
        gap: u32,
        count: usize,
    },
}

impl FollowTiming {
    /// One-based index of a later contact (1 is the first follow-up).
    pub fn delay(self, n: usize) -> u32 {
        match self {
            Self::Interval { gap, count } if n <= count => gap * n as u32,
            Self::Events(steps) if n > 0 => steps.get(n - 1).copied().unwrap_or(0),
            _ => 0,
        }
    }
}

impl AttackTiming {
    /// The same cast striking again at `event` of its clip.
    pub const fn then_at(mut self, event: f64) -> Self {
        self.follow[0] = Some(event);
        self
    }
    pub fn with_clip(self, (event, seconds): (f64, f64)) -> Self {
        Self { t: seconds, s: 1., event: Some(event), ..self }
    }
    /// Scales the clip duration to the attack interval within its allowed limits. The strike follows
    /// either its animation time at the scaled speed or the scaled pre-strike delay, and cannot occur
    /// after the cast ends. `slow` is the owner's slow factor (1: none), which widens the cap
    /// (crate::clip::playback_scale).
    pub fn swing(&self, iv: f64, slow: f64) -> (f64, f64) {
        if let Some(p) = self.three {
            // the ability itself has no clip — one cast = the interval; the strike at k3 × Tb + k3 × event ÷ s
            let k = self.three_scale(iv, p);
            let strike = self
                .event
                .map_or(iv, |e| (k * p.begin + k * e / self.s).min(iv));
            return (strike, iv);
        }
        let t = self.t / self.s;
        let k = self.scale(iv, slow);
        let cast = if self.whole_interval { iv } else { k * t };
        let strike = if self.wait {
            self.event.map_or(cast, |e| (k * e / self.s).min(cast))
        } else {
            (k * self.pre_delay).min(cast)
        };
        (strike, cast)
    }
    /// The clip's playback scale against the attack interval: under a slowdown the cap becomes min(cap / slow,
    /// 2.5), unless a slowdown does not touch the ability.
    fn scale(&self, iv: f64, slow: f64) -> f64 {
        if self.from_animation {
            return 1.;
        }
        let slow = if self.slowed { slow } else { 1. };
        crate::clip::playback_scale(
            f64::from(self.t as f32 / self.s as f32),
            None,
            (self.max_scale >= 0.).then_some(self.max_scale),
            iv,
            slow,
        )
    }
    /// Scale all three segments against the attack interval.
    /// Return the opening wait in frames, playback speed
    /// of the strike segment and timeout in frames.
    pub fn three_playback(&self, frame: Frame, iv: f64) -> Option<(u32, f32, u32)> {
        let p = self.three?;
        let k = self.three_scale(iv, p);
        let fb = if p.begin > 0. {
            frame.wait((k * p.begin) as f32)
        } else {
            0
        };
        let timeout = frame.wait(iv as f32);
        Some((fb, (1. / k as f32) * self.s as f32, timeout))
    }
    fn three_scale(&self, iv: f64, p: ThreePart) -> f64 {
        let mut k = iv / (p.begin + self.t / self.s + p.end);
        if p.min_scale >= 0. {
            k = k.max(p.min_scale);
        }
        if self.max_scale >= 0. {
            k = k.min(self.max_scale);
        }
        k
    }
    /// When the opening plays only on the first attack, omit
    /// its duration on later attacks in the same sequence.
    /// An attack with a clip of its own for those plays it.
    pub fn continued(&self) -> Self {
        match self.three {
            Some(p) if p.first_only => Self {
                three: Some(ThreePart { begin: 0., ..p }),
                ..*self
            },
            _ => match self.later {
                Some((t, event)) => Self {
                    t,
                    event: Some(event),
                    later: None,
                    ..*self
                },
                None => *self,
            },
        }
    }
    /// The record as the unit faces: the clip for its back when it faces up and has its own, and the clip for a
    /// downward attack when it faces down.
    pub fn facing(&self, dir: &str) -> Self {
        let clip = match dir {
            "UP" => self.back,
            "DOWN" => self.down,
            _ => None,
        };
        clip.map_or(*self, |(t, event)| Self {
            t,
            event: event.map(|e| e.clamp(0., t)),
            back: None,
            down: None,
            ..*self
        })
    }
    /// One of the clips of a random group, by a roll in [0, 1).
    pub fn picked(&self, roll: f64) -> Self {
        let mut left = roll * self.pick.iter().flatten().map(|p| p.1).sum::<f64>();
        let event = self.pick.iter().flatten().find(|p| {
            left -= p.1;
            left < 0.
        });
        Self {
            event: event.map(|p| p.0).or(self.event),
            pick: [None; 3],
            ..*self
        }
    }
    /// An attack that listens to its skill's loop waits for the loop's next event, `elapsed` ticks into the
    /// skill. It gives up after one interval and strikes then.
    pub fn on_channel(&self, frame: Frame, elapsed: u32) -> Self {
        self.channel.map_or(*self, |channel| Self {
            wait: false,
            pre_delay: f64::from(channel.next_event(frame, elapsed)) * frame.seconds,
            channel: None,
            ..*self
        })
    }
    /// Fixed waits round each interval to whole frames; event waits share the original animation clock.
    pub fn follow_ticks(&self, frame: Frame, iv: f64, slow: f64) -> FollowTiming {
        if let Some((delta, count)) = self.trigger_delta {
            return FollowTiming::Interval {
                gap: self.delta_ticks(frame, delta, iv, slow),
                count,
            };
        }
        if self.follow[0].is_none() {
            return FollowTiming::Single;
        }
        let ticks = self.strike_ticks(frame, iv, slow);
        let mut last = 0;
        FollowTiming::Events(self.follow.map(|event| {
            event.map_or(0, |e| {
                let mut next = *self;
                next.event = Some(e);
                last = next.strike_ticks(frame, iv, slow).saturating_sub(ticks).max(last + 1);
                last
            })
        }))
    }

    /// Frames from the cast to its end: up to its last strike, then what is left of the cast, at least
    /// `min_post_delay` and one frame.
    pub fn cast_ticks(&self, frame: Frame, iv: f64, slow: f64) -> u32 {
        let last = self.strike_ticks(frame, iv, slow)
            + match self.follow_ticks(frame, iv, slow) {
                FollowTiming::Single => 0,
                FollowTiming::Events(steps) => steps[0].max(steps[1]),
                FollowTiming::Interval { gap, count } => gap * count as u32,
            };
        let left = self.swing(iv, slow).1 - f64::from(last) * frame.seconds;
        last + frame.wait(left.max(self.min_post_delay) as f32)
    }

    /// Frames between two hits at the clip's playback scale.
    pub fn delta_ticks(&self, frame: Frame, delta: f64, iv: f64, slow: f64) -> u32 {
        frame.wait((delta * self.scale(iv, slow)) as f32)
    }

    /// Count logic ticks from the cast to
    /// its strike. Animation time advances
    /// once per frame, starting on the casting
    /// frame. The event fires at the first
    /// step strictly past its strike time
    /// and the waiting attack sees it on
    /// the next tick. A fixed delay
    /// rounds to the nearest frame, ties to
    /// even, and waits at least one frame.
    pub fn strike_ticks(&self, frame: Frame, iv: f64, slow: f64) -> u32 {
        if let Some(p) = self.three {
            // Round the scaled opening to whole frames with
            // a minimum of one, or zero when absent. Then wait
            // for the strike event or the attack's timeout.
            let k = self.three_scale(iv, p);
            let timeout = frame.wait(iv as f32);
            let fb = if p.begin > 0. {
                frame.wait((k * p.begin) as f32)
            } else {
                0
            };
            let Some(event) = self.event else {
                return timeout;
            };
            return (fb + event_steps(frame, event as f32, (1. / k as f32) * self.s as f32))
                .min(timeout);
        }
        let k = self.scale(iv, slow);
        if !self.wait {
            return frame.wait(self.swing(iv, slow).0 as f32);
        }
        let Some(event) = self.event else {
            // no event: the wait's timeout, the cast's end
            return frame.wait(self.swing(iv, slow).1 as f32);
        };
        event_steps(frame, event as f32, (1. / k as f32) * self.s as f32)
    }
}

/// Advance playback time once per frame. The event
/// fires on the first step strictly past its time.
fn event_steps(frame: Frame, event: f32, speed: f32) -> u32 {
    event_steps_from(frame, event, 0., speed)
}

/// `event_steps` from an animation time already reached (`time`): the steps still to come.
pub fn event_steps_from(frame: Frame, event: f32, mut time: f32, speed: f32) -> u32 {
    let mut n = 0u32;
    while time <= event && n < 100_000 {
        time += speed * frame.single;
        n += 1;
    }
    n
}

/// The animation time after `steps` more frames at `speed` (accumulated in float as `event_steps`).
pub fn advance_animation(frame: Frame, mut time: f32, speed: f32, steps: u32) -> f32 {
    for _ in 0..steps {
        time += speed * frame.single;
    }
    time
}

impl EnemyDef {
    /// The enemy's basic attacks in `mode`, unblocked and blocked.
    pub fn basic_attacks(&self, mode: usize) -> (Option<&AttackTiming>, Option<&AttackTiming>) {
        let (free, blocked) = self
            .mode_attacks
            .get(mode)
            .map(|(free, blocked)| (free.as_ref(), blocked.as_ref()))
            .filter(|(free, blocked)| free.is_some() || blocked.is_some())
            .unwrap_or((self.attack_timing.as_ref(), self.combat_timing.as_ref()));
        (free.or(blocked), blocked.or(free))
    }
    /// Whether the blocked and the unblocked attack of `mode` each have a cooldown of their own.
    pub fn own_combat_cooldown(&self, mode: usize) -> bool {
        self.own_combat_modes >> mode & 1 != 0
    }
    /// The speed of what the attack of `mode` throws, unblocked or blocked; None when it strikes on its event.
    pub fn shot_speed(&self, mode: usize, blocked: bool) -> Option<f64> {
        /// Fast enough to be on its target the next frame: a projectile attached to it.
        const ATTACHED: f64 = 1e6;
        let speed = crate::projectile_flight::flight(self.shot(mode, blocked)?).speed;
        Some(if speed > 0. { speed } else { ATTACHED })
    }
    /// The projectile of that attack.
    fn shot(&self, mode: usize, blocked: bool) -> Option<&'static str> {
        let (free, held) = *self.shots.get(mode).or(self.shots.first())?;
        if blocked { held } else { free }
    }
    /// It vanishes with the enemy.
    pub fn shot_bound(&self, mode: usize, blocked: bool) -> bool {
        self.shot(mode, blocked).is_some_and(crate::projectile_source::stops_with_source)
    }
    /// Return wind-up and recovery time for a normal attack at interval iv.
    /// Prefer explicit attack timing. Otherwise speed up the animation for faster
    /// attacks, preserving its normal speed for slower ones. Use its midpoint
    /// if no strike time is given, or return None if there is no timing at all.
    pub fn attack_swing(
        &self,
        timing: Option<AttackTiming>,
        iv: f64,
        slow: f64,
    ) -> Option<(f64, f64)> {
        if let Some(t) = timing {
            let (strike, cast) = t.swing(iv, slow);
            // Apply any minimum recovery time after the last strike.
            return Some((strike, (cast - strike).max(t.min_post_delay)));
        }
        let a = self.attack_anim.filter(|a| a.dur > 0.)?;
        let speed = if iv > 0. && iv < a.dur {
            a.dur / iv
        } else {
            1.
        };
        let hit = a.hit.unwrap_or(a.dur / 2.).clamp(0., a.dur);
        Some((hit / speed, (a.dur - hit) / speed))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HitArea {
    pub w: f64,
    pub h: f64,
    pub dx: f64,
    pub dy: f64,
}

impl HitArea {
    pub fn bounds(self, x: f64, y: f64) -> [f64; 4] {
        let (cx, cy) = (x + self.dx, y + self.dy);
        [
            cx - self.w / 2.,
            cx + self.w / 2.,
            cy - self.h / 2.,
            cy + self.h / 2.,
        ]
    }

    pub fn keys(self, x: f64, y: f64, rows: i32, columns: i32) -> impl Iterator<Item = u16> {
        let [x0, x1, y0, y1] = self.bounds(x, y);
        let span = |lo: f64, hi: f64, limit: i32| {
            crate::math::floor_to_i32(lo + 0.5 + 1e-9).max(0)
                ..=crate::math::ceil_to_i32(hi - 0.5 - 1e-9).min(limit - 1)
        };
        let cols = span(x0, x1, columns);
        span(y0, y1, rows).flat_map(move |r| cols.clone().map(move |c| (r * columns + c) as u16))
    }
}

#[derive(Clone, Debug)]
pub struct EnemyDef {
    pub key: String,
    pub rank: String,
    pub tags: Vec<String>,
    pub max_hp: f64,
    pub atk: f64,
    pub def: f64,
    pub res: f64,
    pub aspd: f64,
    pub bat: f64,
    pub range_radius: f64,
    pub move_speed: f64,
    pub mass_level: f64,
    pub lpr: f64,
    pub flying: bool,
    pub no_air_targets: bool,
    pub melee: bool,
    pub ranged_apply_way: bool,
    pub dmg_type: DamageType,
    pub immune: Vec<StatusImmunity>,
    pub taunt_level: f64,
    pub block_cnt: f64,
    pub ep_resistance: f64,
    pub ep_damage_resistance: f64,
    pub hp_recovery_per_sec: f64,
    pub not_count_in_total: bool,
    pub hit_area: Option<HitArea>,
    /// The enemy's fixed physical trigger. An explicit skill grid uses hit_area alone, even for an enemy
    /// with a larger physical trigger.
    pub own_box: Option<HitArea>,
    pub trigger_radius: f64,
    pub static_body: bool,
    pub attack_anim: Option<AttackAnim>,
    /// The basic attack of the default mode while nobody blocks the enemy, and while blocked too without
    /// `combat_timing`.
    pub attack_timing: Option<AttackTiming>,
    /// The basic attack of the default mode while blocked, where it is timed differently.
    pub combat_timing: Option<AttackTiming>,
    /// The attacks of every mode, where they differ (enemy_attack.rs).
    pub mode_attacks: &'static [crate::enemy_attack::ModeAttacks],
    /// The modes whose free and blocked attacks each have a cooldown of their own, as bits.
    pub own_combat_modes: u8,
    /// Bit mask of attack modes limited to ground targets while unblocked.
    pub ground_only_modes: u8,
    /// What the attacks of every mode throw (enemy_attack.rs).
    pub shots: &'static [crate::enemy_attack::ModeShots],
    pub attack_moves: bool,
    pub ability: Option<EnemyAbility>,
    pub child_keys: Vec<Option<String>>,
    /// Seconds the enemy stays in its spawning state after it appears: the pack's `bornDelay` if given,
    /// else the enemy's own default (enemy_born.rs).
    pub born_delay: f64,
}

/// The five enemies every round effect's `enemy_exclude` names (`aceffect_enemy_*`): they take none
/// of the round's HP, ATK, movement or attack speed bonuses.
/// Supply-line HP bonuses exclude these and the supply-exempt devices; the device kits divide their
/// health by `supplyHpMul` (hit_count, helm_shell and echo).
pub const ROUND_EFFECT_EXCLUDED: [&str; 5] = [
    "enemy_9012_acloon",
    "enemy_9024_acsgnt",
    "enemy_9025_aclts",
    "enemy_9026_acltm",
    "enemy_9038_achest",
];

/// Whether the spawned enemy, by its own identity, is outside the round-wide bonuses.
pub fn round_effects_exclude(key: &str) -> bool {
    ROUND_EFFECT_EXCLUDED.contains(&key)
}

/// Each canonical enemy ID caches its most recent overrides and definition.
/// Each fight gets a copy with independent counters.
#[derive(Debug, Default)]
pub struct EnemyTable {
    records: Value,
    bases: RwLock<HashMap<String, (Value, Arc<EnemyDef>)>>,
}

#[test]
fn enemy_cache_replaces_overrides_and_respects_canonical_keys() {
    use serde_json::json;
    let table = EnemyTable::new(json!({"base":{"hooks":[]},"alias":{"key":"base","hooks":[]}}));
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    static READS: AtomicUsize = AtomicUsize::new(0);
    for hp in (1..=256).chain([256, 1]) {
        let overrides = json!({"base":{"stats":{"maxHp":hp}}});
        let def = table.enemy("base", &overrides, &Value::Null, |_, _, _| {
            READS.fetch_add(1, Relaxed);
            None
        }).unwrap();
        assert_eq!(def.max_hp, hp as f64);
    }
    assert_eq!(READS.load(Relaxed), 257);
    assert_eq!(table.bases.read().unwrap().len(), 1);
    for hp in [91, 92, 91] {
        let overrides = json!({"base":{"stats":{"maxHp":hp}}});
        let def = table.enemy("alias", &overrides, &Value::Null, |_, _, _| None).unwrap();
        assert_eq!(def.max_hp, hp as f64);
    }
}

impl EnemyTable {
    pub fn new(records: Value) -> Self {
        Self {
            records,
            bases: Default::default(),
        }
    }

    pub fn records(&self) -> &Value {
        &self.records
    }

    /// The enemy a spawn puts on the field. `overrides` are the wave's, by enemy key.
    pub fn enemy(
        &self,
        key: &str,
        overrides: &Value,
        mods: &Value,
        read_ability: AbilityReader,
    ) -> Result<EnemyDef, String> {
        let canonical = self.records[key]["key"].as_str().unwrap_or(key);
        let over = &overrides[key];
        let known = self.bases.read().unwrap().get(key).and_then(|(record, base)| {
            same_record(record, over).then(|| base.clone())
        });
        let base = match known {
            Some(base) => base,
            None => {
                let def = enemy_definition(&self.records, overrides, key, true, read_ability)?;
                let base = Arc::new(def);
                if canonical == key {
                    self.bases.write().unwrap().insert(key.to_owned(), (over.clone(), base.clone()));
                }
                base
            }
        };
        let mut def = EnemyDef::clone(&base);
        if let Some(ability) = &mut def.ability {
            ability.config = (*ability.config).copy();
        }
        def.scale(key, mods);
        Ok(def)
    }
}

/// Equal, keys in the same order: records copied from one source, compared without a lookup.
pub fn same_record(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter().zip(b).all(|((k, v), (l, w))| k == l && same_record(v, w))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(v, w)| same_record(v, w))
        }
        _ => a == b,
    }
}

/// Resolve one queued enemy from loose records. A definition recorded as null uses the engine's fallback.
pub fn enemy_for_spawn(
    definitions: &Value,
    overrides: &Value,
    spawn: &Value,
    full_content: bool,
    read_ability: AbilityReader,
) -> Result<EnemyDef, String> {
    let key = spawn["enemyKey"].as_str().ok_or("missing enemy key")?;
    let mut def = enemy_definition(definitions, overrides, key, full_content, read_ability)?;
    def.scale(key, &spawn["mods"]);
    Ok(def)
}

impl EnemyDef {
    /// The round's modifiers of a spawn.
    fn scale(&mut self, key: &str, mods: &Value) {
        if !mods.is_object() {
            return;
        }
        let factor = |name: &str, positive: bool| {
            let x = finite_or(&mods[name], 1.0);
            if x < 0.0 || (positive && x <= 0.0) {
                1.0
            } else {
                x
            }
        };
        self.def *= factor("defMul", false);
        self.res *= factor("resMul", false);
        if round_effects_exclude(key) {
            return;
        }
        self.max_hp *= factor("hpMul", true);
        self.atk *= factor("atkMul", false);
        self.move_speed *= factor("speedMul", false);
        self.aspd += finite_or(&mods["aspdAdd"], 0.0);
    }
}

fn enemy_definition(
    definitions: &Value,
    overrides: &Value,
    key: &str,
    full_content: bool,
    read_ability: AbilityReader,
) -> Result<EnemyDef, String> {
    let record = definitions
        .get(key)
        .ok_or_else(|| format!("missing enemy definition {key}"))?;
    if record.is_null() && full_content {
        // Unknown IDs may still name a registered hook, which cannot be established without a definition.
        return Err(format!("unsupported unknown enemy {key}"));
    }
    let canonical_key = record["key"].as_str().unwrap_or(key);
    let mode_attacks = crate::enemy_attack::enemy_attacks(canonical_key);
    let (free, blocked) = mode_attacks.first().copied().unwrap_or_default();
    let ability_record = &record["ability"];
    let mut ability = None;
    if full_content {
        let hooks = record["hooks"]
            .as_array()
            .ok_or_else(|| format!("missing enemy hooks for {key}"))?;
        // Abilities authored directly against an enemy key have no pack hook.
        if (hooks.is_empty() && ability_record.is_null())
            || hooks
                .first()
                .and_then(Value::as_str)
                .is_some_and(|hook| Some(hook) == ability_record["key"].as_str())
        {
            ability = read_ability(
                canonical_key,
                ability_record,
                &overrides[canonical_key],
            );
        }
        if let Some(hook) = hooks.get(usize::from(ability.is_some())) {
            return Err(format!(
                "unsupported enemy hook {}",
                hook.as_str().unwrap_or(key)
            ));
        }
    }

    let override_record = &overrides[canonical_key];
    let stats = if override_record.is_null() {
        &overrides[key]["stats"]
    } else {
        &override_record["stats"]
    };
    let base = |name: &str, fallback: f64| record[name].as_f64().unwrap_or(fallback);
    let value = |name: &str, fallback| finite_or(&stats[name], base(name, fallback));
    let clamp = |name: &str, fallback, lower| {
        if stats.is_null() {
            base(name, fallback)
        } else {
            value(name, fallback).max(lower)
        }
    };
    let hp_override = stats["maxHp"]
        .as_null()
        .map_or(&stats["maxHp"], |_| &stats["hp"]);
    let max_hp = finite_or(hp_override, base("maxHp", 2000.0)).max(1.0);
    let base_aspd = base("aspd", 100.0);
    let mut aspd = value("aspd", 100.0);
    if aspd == 0.0 {
        aspd = base_aspd;
    }
    // Clamp base attack speed to at least 20 before adding bonuses. A base
    // value of zero therefore starts at 20 plus the round's attack-speed bonus.
    aspd = aspd.max(20.0);
    let strings = &override_record["talents"]["bbStr"];
    let child_override = match ability_record["childOverride"].as_str() {
        Some(field) => strings[field].as_str(),
        None => strings["DeadSpawn.enemy_key"]
            .as_str()
            .or_else(|| strings["deathrattle.enemy_key"].as_str()),
    };
    Ok(EnemyDef {
        key: canonical_key.to_owned(),
        own_box: crate::colliders::enemy_box(canonical_key).map(|[w, h, dx, dy]| HitArea {
            w,
            h,
            dx,
            dy,
        }),
        trigger_radius: crate::colliders::enemy_radius(canonical_key),
        rank: record["rank"].as_str().unwrap_or("NORMAL").to_owned(),
        tags: record["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        max_hp,
        atk: clamp("atk", 200.0, 0.0),
        def: clamp("def", 100.0, 0.0),
        res: clamp("res", 0.0, 0.0),
        aspd,
        bat: clamp("bat", 2.0, 0.1),
        range_radius: clamp("rangeRadius", 0.0, 0.0),
        move_speed: clamp("moveSpeed", 1.0, 0.0),
        mass_level: value("massLevel", 1.0),
        lpr: value("lpr", 1.0),
        no_air_targets: record["noAirTargets"] == true || record["ability"]["noAirTargets"] == true,
        flying: record["motion"].as_str() == Some("FLY"),
        melee: record["applyWay"].as_str().unwrap_or("MELEE") == "MELEE",
        ranged_apply_way: matches!(record["applyWay"].as_str(), Some("RANGED" | "ALL")),
        dmg_type: DamageType::from_data(record["dmgType"].as_str().unwrap_or("phys"))
            .ok_or_else(|| format!("damage type {}", record["dmgType"]))?,
        immune: record["immune"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(StatusImmunity::from_data)
            .collect(),
        taunt_level: base("tauntLevel", 0.0),
        // The volume the level writes, else the enemy's own (enemy_block.rs). The blockCnt of an enemy record is how
        // many units the enemy blocks.
        block_cnt: finite_or(
            &stats["blockCnt"],
            crate::enemy_block::enemy_block_volume(canonical_key),
        ),
        ep_resistance: base("epResistance", 0.0),
        ep_damage_resistance: base("epDamageResistance", 0.0),
        hp_recovery_per_sec: base("hpRecoveryPerSec", 0.0),
        not_count_in_total: record["notCountInTotal"].as_bool().unwrap_or(false),
        hit_area: record["hitArea"]
            .is_object()
            .then(|| {
                let area = &record["hitArea"];
                HitArea {
                    w: area["w"].as_f64().unwrap_or_default(),
                    h: area["h"].as_f64().unwrap_or_default(),
                    dx: area["dx"].as_f64().unwrap_or_default(),
                    dy: area["dy"].as_f64().unwrap_or_default(),
                }
            })
            .filter(|area| area.w > 0. && area.h > 0.),
        static_body: record["staticBody"].as_bool().unwrap_or(false),
        attack_anim: record["attackAnim"]["dur"].as_f64().map(|dur| AttackAnim {
            dur,
            hit: record["attackAnim"]["hit"].as_f64(),
        }),
        attack_timing: free.or(blocked).or_else(|| attack_timing_record(&record["attackTiming"])),
        combat_timing: blocked,
        mode_attacks,
        own_combat_modes: crate::enemy_attack::own_combat_modes(canonical_key),
        ground_only_modes: crate::enemy_attack::ground_only_modes(canonical_key),
        shots: crate::enemy_attack::shots(canonical_key),
        attack_moves: record["attackMoves"].as_bool().unwrap_or(false),
        born_delay: record["bornDelay"]
            .as_f64()
            .unwrap_or_else(|| crate::enemy_born::enemy_born_delay(canonical_key))
            .max(0.),
        ability,
        child_keys: if let Some(options) = ability_record["childOptions"].as_array() {
            options
                .iter()
                .map(|option| {
                    option["override"]
                        .as_str()
                        .and_then(|name| strings[name].as_str())
                        .or_else(|| option["key"].as_str())
                        .map(str::to_owned)
                })
                .collect()
        } else {
            child_override
                .or_else(|| ability_record["child"].as_str())
                .map(|key| Some(key.to_owned()))
                .into_iter()
                .collect()
        },
    })
}

pub fn finite_or(value: &Value, default: f64) -> f64 {
    let number = match value {
        Value::Number(n) => n.as_f64(),
        Value::Bool(v) => Some(u8::from(*v) as f64),
        Value::String(s) if !s.is_empty() => {
            let s = s.trim();
            if s.is_empty() {
                Some(0.0)
            } else {
                s.parse().ok()
            }
        }
        _ => None,
    };
    number.filter(|n| n.is_finite()).unwrap_or(default)
}

/// A clip's time, which lies on a thirtieth of a second. The pack rounds it to six places, and the frame an event is
/// passed on (`event_steps`) hangs on the rest.
fn clip_time(t: f64) -> f64 {
    let frame = (t * 30.).round() / 30.;
    if (t - frame).abs() < 1e-6 { frame } else { t }
}

/// Pack `attackTiming` / an `attackWindup` record: None when absent, null or incomplete.
pub fn attack_timing_record(v: &Value) -> Option<AttackTiming> {
    let t = v["T"].as_f64().filter(|t| t.is_finite() && *t > 0.).map(clip_time)?;
    let wait = match v["wait"].as_f64()? {
        1. => true,
        0. => false,
        _ => return None,
    };
    Some(AttackTiming {
        t,
        s: v["s"]
            .as_f64()
            .filter(|s| s.is_finite() && *s > 0.)
            .unwrap_or(1.),
        // An ability without a clip keeps its playback scale at 1. Timed by its cooldown, its cast lasts that
        // cooldown (T), and a fixed volley ends on its last hit.
        whole_interval: v["fullCast"].as_u64() == Some(1)
            || v["noClip"].as_u64() == Some(1)
                && v["timeMode"].as_u64() != Some(2)
                && v["triggerDelta"].as_f64().is_none_or(|delta| delta <= 0.),
        from_animation: v["timeMode"].as_u64() == Some(1) || v["noClip"].as_u64() == Some(1),
        mode_volley: v.get("modeVolley").and_then(|m| {
            Some((
                m["mode"].as_u64()? as usize,
                m["triggerDelta"].as_f64()?,
                m["additionalTimes"].as_u64()? as usize,
            ))
        }),
        trigger_delta: v["triggerDelta"]
            .as_f64()
            .zip(v["additionalTimes"].as_u64())
            .map(|(dt, count)| (dt, count as usize)),
        follow: std::array::from_fn(|i| {
            v["followEvents"][i].as_f64().map(clip_time).filter(|&e| e > 0. && e <= t)
        }),
        event: v["event"]
            .as_f64()
            .filter(|e| e.is_finite())
            .map(|e| clip_time(e).clamp(0., t)),
        wait,
        max_scale: v["mas"].as_f64().filter(|m| m.is_finite())?,
        pre_delay: v["preDelay"]
            .as_f64()
            .filter(|p| p.is_finite())
            .unwrap_or(0.)
            .max(0.),
        min_post_delay: v["minPostDelay"]
            .as_f64()
            .filter(|p| p.is_finite())
            .unwrap_or(0.)
            .max(0.),
        cycle: v["model"].as_f64() == Some(2.),
        interrupt: v["interrupt"].as_f64() == Some(1.),
        back: facing_clip(&v["back"]),
        down: facing_clip(&v["down"]),
        channel: v["loop"].as_object().and_then(|l| {
            Some(Channel {
                begin: clip_time(l["begin"].as_f64()?),
                t: l["T"].as_f64().filter(|t| *t > 0.).map(clip_time)?,
                event: clip_time(l["event"].as_f64()?),
            })
        }),
        pick: std::array::from_fn(|i| v["pick"][i][0].as_f64().map(clip_time).zip(v["pick"][i][1].as_f64())),
        select: v["select"].as_u64().filter(|s| *s <= 3).unwrap_or(0) as u8,
        aim: match v["aim"].as_u64() {
            Some(1) => Retarget::Keep,
            Some(2) => Retarget::Input,
            Some(3) => Retarget::Around,
            Some(4) => Retarget::Point,
            _ => Retarget::Search,
        },
        three: three_part(&v["three"]),
        reload: three_part(&v["reload"]),
        slowed: true,
        later: None,
        group: v["group"].as_u64() == Some(1),
        projectile: match v.get("projectile") {
            Some(Value::String(key)) => crate::projectile_flight::find(key)
                .map(|f| Projectile::Thrown(Throw { speed: f.speed, wait: f.wait })),
            Some(Value::Null) => Some(Projectile::None),
            _ => None,
        },
        bound: v["projectile"].as_str().is_some_and(crate::projectile_source::stops_with_source),
        shot_wait: match (v["waitShot"].is_null(), v["keepShot"].is_null()) {
            (true, _) => ShotWait::No,
            (false, true) => ShotWait::Clear,
            (false, false) => ShotWait::Keep,
        },
        no_target: !v["noTarget"].is_null(),
        close: !v["close"].is_null(),
    })
}

fn facing_clip(v: &Value) -> Option<(f64, Option<f64>)> {
    v["T"]
        .as_f64()
        .filter(|t| t.is_finite() && *t > 0.)
        .map(|t| (clip_time(t), v["event"].as_f64().filter(|e| e.is_finite()).map(clip_time)))
}

fn three_part(p: &Value) -> Option<ThreePart> {
    p.is_object().then(|| {
        let time = |k: &str| {
            p[k].as_f64()
                .filter(|x| x.is_finite() && *x > 0.)
                .map_or(0., clip_time)
        };
        ThreePart {
            begin: time("begin"),
            first_only: p["first"].as_f64() == Some(1.),
            end: time("end"),
            min_scale: p["min"].as_f64().filter(|x| x.is_finite()).unwrap_or(-1.),
            fix_slow: p["fix"].as_f64() == Some(1.),
        }
    })
}
