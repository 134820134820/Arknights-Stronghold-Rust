use crate::combat::{DamageType, StatusImmunity};
use serde_json::Value;
use std::{any::Any, fmt::Debug, rc::Rc};

trait AbilityConfig: Any + Debug {}
impl<T: Any + Debug> AbilityConfig for T {}

/// A crate-defined ability bound to its registration once during argument decoding.
#[derive(Clone, Debug)]
pub struct EnemyAbility {
    slot: usize,
    config: Rc<dyn AbilityConfig>,
}

impl EnemyAbility {
    pub fn new<T: Any + Debug>(slot: usize, config: T) -> Self {
        Self {
            slot,
            config: Rc::new(config),
        }
    }

    pub fn slot(&self) -> usize {
        self.slot
    }

    pub fn config<T: Any>(&self) -> Option<&T> {
        (self.config.as_ref() as &dyn Any).downcast_ref()
    }
}

pub type AbilityReader = fn(&str, &Value, &Value, &Value) -> Option<EnemyAbility>;

#[derive(Clone, Copy, Debug)]
pub struct AttackAnim {
    pub dur: f64,
    pub hit: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct AttackTiming {
    pub t: f64,
    pub s: f64,
    pub event: Option<f64>,
    pub wait: bool,
    pub max_scale: f64,
    pub pre_delay: f64,
    pub min_post_delay: f64,
    pub cycle: bool,
    pub interrupt: bool,
    pub back: Option<(f64, Option<f64>)>,
    pub select: u8,
    pub three: Option<ThreePart>,
}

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
    pub fix_slow: bool,
}

/// Fixed-point battle frame duration converted to f32.
pub const CLIENT_FRAME: f32 = 0.033_333_3015;

impl AttackTiming {
    pub fn swing(&self, iv: f64) -> (f64, f64) {
        if let Some(p) = self.three {
            let k = self.three_scale(iv, p);
            let strike = self
                .event
                .map_or(iv, |e| (k * p.begin + k * e / self.s).min(iv));
            return (strike, iv);
        }
        let t = self.t / self.s;
        let mut k = (iv / t).max(0.1);
        if self.max_scale >= 0. {
            k = k.min(self.max_scale);
        }
        let cast = k * t;
        let strike = if self.wait {
            self.event.map_or(cast, |e| (k * e / self.s).min(cast))
        } else {
            (k * self.pre_delay).min(cast)
        };
        (strike, cast)
    }
    pub fn three_playback(&self, iv: f64) -> Option<(u32, f32, u32)> {
        let p = self.three?;
        let k = self.three_scale(iv, p);
        let fb = if p.begin > 0. {
            ((((k * p.begin) as f32) / CLIENT_FRAME).round_ties_even() as u32).max(1)
        } else {
            0
        };
        let timeout = ((iv as f32 / CLIENT_FRAME).round_ties_even() as u32).max(1);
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
    pub fn continued(&self) -> Self {
        match self.three {
            Some(p) if p.first_only => Self {
                three: Some(ThreePart { begin: 0., ..p }),
                ..*self
            },
            _ => *self,
        }
    }
    /// Use back-facing attack timing when available and the unit faces back.
    pub fn facing(&self, back: bool) -> Self {
        match self.back.filter(|_| back) {
            Some((t, event)) => Self {
                t,
                event: event.map(|e| e.clamp(0., t)),
                back: None,
                ..*self
            },
            None => *self,
        }
    }
    pub fn strike_ticks(&self, iv: f64) -> u32 {
        if let Some(p) = self.three {
            let k = self.three_scale(iv, p);
            let timeout = ((iv as f32 / CLIENT_FRAME).round_ties_even() as u32).max(1);
            let fb = if p.begin > 0. {
                ((((k * p.begin) as f32) / CLIENT_FRAME).round_ties_even() as u32).max(1)
            } else {
                0
            };
            let Some(event) = self.event else {
                return timeout;
            };
            return (fb + event_steps(event as f32, (1. / k as f32) * self.s as f32)).min(timeout);
        }
        let t = self.t / self.s;
        let mut k = (iv / t).max(0.1);
        if self.max_scale >= 0. {
            k = k.min(self.max_scale);
        }
        if !self.wait {
            let wait = (k * self.pre_delay).min(k * t) as f32;
            let frames = (wait / CLIENT_FRAME).round_ties_even();
            return (frames as u32).max(1);
        }
        let Some(event) = self.event else {
            // no event: the wait's timeout, the cast's end (the data leaves such records out)
            return ((k * t) as f32 / CLIENT_FRAME).round_ties_even().max(1.) as u32;
        };
        event_steps(event as f32, (1. / k as f32) * self.s as f32)
    }
}

fn event_steps(event: f32, speed: f32) -> u32 {
    event_steps_from(event, 0., speed)
}

/// `event_steps` from an animation time already reached (`time`): the steps still to come.
pub fn event_steps_from(event: f32, mut time: f32, speed: f32) -> u32 {
    let mut n = 0u32;
    while time <= event && n < 100_000 {
        time += speed * CLIENT_FRAME;
        n += 1;
    }
    n
}

/// The animation time after `steps` more frames at `speed` (accumulated in float as `event_steps`).
pub fn advance_animation(mut time: f32, speed: f32, steps: u32) -> f32 {
    for _ in 0..steps {
        time += speed * CLIENT_FRAME;
    }
    time
}

impl EnemyDef {
    /// Return wind-up and recovery time for a normal attack at interval iv.
    /// Prefer explicit attack timing. Otherwise speed up the animation for faster
    /// attacks, preserving its normal speed for slower ones. Use its midpoint
    /// if no strike time is given, or return None if there is no timing at all.
    pub fn attack_swing(&self, iv: f64) -> Option<(f64, f64)> {
        if let Some(t) = &self.attack_timing {
            let (strike, cast) = t.swing(iv);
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
    pub static_body: bool,
    pub attack_anim: Option<AttackAnim>,
    pub attack_timing: Option<AttackTiming>,
    pub attack_moves: bool,
    pub ability: Option<EnemyAbility>,
    pub child_keys: Vec<Option<String>>,
    /// Seconds the enemy waits in its entrance delay after appearing (from the pack's
    /// `bornDelay` field or optional `season/bornDelay.json` overlay; defaults to 0).
    pub born_delay: f64,
}

pub fn round_effects_exclude(key: &str) -> bool {
    matches!(
        key,
        "enemy_9012_acloon"
            | "enemy_9024_acsgnt"
            | "enemy_9025_aclts"
            | "enemy_9026_acltm"
            | "enemy_9038_achest"
    )
}

/// Resolve an ordinary queued enemy. A definition recorded as null uses the engine's fallback.
pub fn enemy_for_spawn(
    definitions: &Value,
    overrides: &Value,
    spawn: &Value,
    full_content: bool,
    read_ability: AbilityReader,
) -> Result<EnemyDef, String> {
    let key = spawn["enemyKey"].as_str().ok_or("missing enemy key")?;
    let record = definitions
        .get(key)
        .ok_or_else(|| format!("missing enemy definition {key}"))?;
    if record.is_null() && full_content {
        // Unknown IDs may still name a registered hook, which cannot be established without a definition.
        return Err(format!("unsupported unknown enemy {key}"));
    }
    let canonical_key = record["key"].as_str().unwrap_or(key);
    let ability_record = &record["ability"];
    let mut ability = None;
    if full_content {
        let hooks = record["hooks"]
            .as_array()
            .ok_or_else(|| format!("missing enemy hooks for {key}"))?;
        if hooks
            .first()
            .and_then(Value::as_str)
            .is_some_and(|hook| Some(hook) == ability_record["key"].as_str())
        {
            ability = read_ability(
                canonical_key,
                ability_record,
                &overrides[canonical_key],
                spawn,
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
    let mods = &spawn["mods"];
    let round_excluded = round_effects_exclude(key);
    let mul = |name: &str, positive| {
        if round_excluded && matches!(name, "hpMul" | "atkMul" | "speedMul") {
            return 1.0;
        }
        let x = finite_or(&mods[name], 1.0);
        if x < 0.0 || (positive && x <= 0.0) {
            1.0
        } else {
            x
        }
    };
    let hp_override = stats["maxHp"]
        .as_null()
        .map_or(&stats["maxHp"], |_| &stats["hp"]);
    let max_hp = finite_or(hp_override, base("maxHp", 2000.0)).max(1.0) * mul("hpMul", true);
    let base_aspd = base("aspd", 100.0);
    let mut aspd = value("aspd", 100.0);
    if aspd == 0.0 {
        aspd = base_aspd;
    }
    // Clamp base attack speed to at least 20 before adding bonuses. A base
    // value of zero therefore starts at 20 plus the round's attack-speed bonus.
    aspd = aspd.max(20.0);
    if !round_excluded {
        aspd += finite_or(&mods["aspdAdd"], 0.0);
    }
    let strings = &override_record["talents"]["bbStr"];
    let child_override = match ability_record["childOverride"].as_str() {
        Some(field) => strings[field].as_str(),
        None => strings["DeadSpawn.enemy_key"]
            .as_str()
            .or_else(|| strings["deathrattle.enemy_key"].as_str()),
    };
    Ok(EnemyDef {
        key: canonical_key.to_owned(),
        rank: record["rank"].as_str().unwrap_or("NORMAL").to_owned(),
        tags: record["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        max_hp,
        atk: clamp("atk", 200.0, 0.0) * mul("atkMul", false),
        def: clamp("def", 100.0, 0.0) * mul("defMul", false),
        res: clamp("res", 0.0, 0.0) * mul("resMul", false),
        aspd,
        bat: clamp("bat", 2.0, 0.1),
        range_radius: clamp("rangeRadius", 0.0, 0.0),
        move_speed: clamp("moveSpeed", 1.0, 0.0) * mul("speedMul", false),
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
        block_cnt: if canonical_key == "enemy_1111_ucommd_2" {
            2.0 // Heavy commander consumes 2 block capacity.
        } else if ability.is_some() {
            finite_or(&ability_record["blockWeight"], clamp("blockCnt", 1.0, 1.0))
        } else {
            clamp("blockCnt", 1.0, 1.0)
        },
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
        attack_timing: attack_timing_record(&record["attackTiming"]),
        attack_moves: record["attackMoves"].as_bool().unwrap_or(false),
        born_delay: record["bornDelay"]
            .as_f64()
            .filter(|v| v.is_finite())
            .unwrap_or(0.)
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

pub fn attack_timing_record(v: &Value) -> Option<AttackTiming> {
    let t = v["T"].as_f64().filter(|t| t.is_finite() && *t > 0.)?;
    let wait = match v["wait"].as_f64()? {
        w if w == 1. => true,
        w if w == 0. => false,
        _ => return None,
    };
    Some(AttackTiming {
        t,
        s: v["s"]
            .as_f64()
            .filter(|s| s.is_finite() && *s > 0.)
            .unwrap_or(1.),
        event: v["event"]
            .as_f64()
            .filter(|e| e.is_finite())
            .map(|e| e.clamp(0., t)),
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
        back: v["back"]["T"]
            .as_f64()
            .filter(|t| t.is_finite() && *t > 0.)
            .map(|t| (t, v["back"]["event"].as_f64().filter(|e| e.is_finite()))),
        select: v["select"].as_u64().filter(|s| *s <= 3).unwrap_or(0) as u8,
        three: v["three"].is_object().then(|| {
            let p = &v["three"];
            let time = |k: &str| {
                p[k].as_f64()
                    .filter(|x| x.is_finite() && *x > 0.)
                    .unwrap_or(0.)
            };
            ThreePart {
                begin: time("begin"),
                first_only: p["first"].as_f64() == Some(1.),
                end: time("end"),
                min_scale: p["min"].as_f64().filter(|x| x.is_finite()).unwrap_or(-1.),
                fix_slow: p["fix"].as_f64() == Some(1.),
            }
        }),
    })
}
