//! Skills that spend SP, for enemies that gain SP by attacking.
//!
//! The SP belongs to the enemy: one pool for all its skills. Each attack that has a target gains SP
//! once, up to the maximum, as it strikes; a ranged attack gains it when the shot is launched, not when
//! it lands. No SP is gained from the moment a skill is cast until its cast ends, so a skill's own hit
//! gains nothing, however far its shot then flies. A skill needs enough SP, its cooldown over and the
//! enemy free to cast. This is asked on the frame the main attack is ready (attack_turn), and the cast
//! takes that attack's place.
use super::*;

/// (enemy, max SP, initial SP) of the enemies that cast by SP. Each gains 1 SP per attack.
const SP_DATA: &[(&str, f64, f64)] = &[
    ("enemy_1183_mlasrt", 3., 0.),
    ("enemy_1362_dfat", 3., 0.),
    ("enemy_1362_dfat_2", 3., 0.),
    ("enemy_1516_jakill", 3., 0.),
    ("enemy_9019_actrpb", 4., 0.),
    ("enemy_9020_actrpc", 2., 0.),
];

fn sp_data(a: &Actor) -> (f64, f64) {
    SP_DATA
        .iter()
        .find(|(key, ..)| *key == a.key())
        .map(|&(_, max, init)| (max, init))
        .unwrap_or_else(|| panic!("{} has no SP data", a.key()))
}

#[derive(Debug)]
struct Sp(f64);

/// The enemy's SP now.
fn sp(a: &Actor) -> f64 {
    a.content()
        .get::<Sp>()
        .map_or_else(|| sp_data(a).1, |sp| sp.0)
}

fn set_sp(a: &mut Actor, value: f64) {
    a.content_mut().insert(Sp(value));
}

/// Whether one of the enemy's skills is casting, which stops SP recovery.
fn recover_stopped(a: &Actor) -> bool {
    any_cast_running(a)
}

/// The enemy's attack struck (its spell, after_attack) with a target: +1 SP up to `maxSp`, unless a skill is casting.
pub(super) fn on_attack(b: &mut Battle, i: usize, targets: &[(usize, u32)]) {
    if !targets.is_empty() {
        gain(b.actor_mut(i));
    }
}

fn gain(a: &mut Actor) {
    if recover_stopped(a) {
        return;
    }
    let (max, _) = sp_data(a);
    let value = (sp(a) + 1.).min(max);
    set_sp(a, value);
}

/// The enemy's SP drops to 0.
pub(super) fn clear(a: &mut Actor) {
    set_sp(a, 0.);
}

/// An enemy skill that spends SP, from its season record.
#[derive(Debug, Clone)]
pub(super) struct SpSkill {
    key: &'static str,
    /// The slot (skill_slots.rs) it runs on, `key`'s.
    timer: &'static str,
    cost: f64,
    cooldown: f64,
    init_cooldown: f64,
    skill: Value,
}

impl SpSkill {
    /// The skill whose prefabKey is `key`; the enemy's record must have it.
    pub(super) fn read(input: &AbilityInput<'_>, key: &'static str) -> Self {
        let skill = input.skill(key);
        assert!(!skill.is_null(), "{} has no skill {key}", input.key);
        let field = |name: &str| {
            simcore_model::json::number(&skill[name])
                .unwrap_or_else(|| panic!("{} skill {key} has no {name}", input.key))
        };
        Self {
            key,
            timer: key,
            cost: field("spCost"),
            cooldown: field("cooldown"),
            init_cooldown: field("initCooldown"),
            skill: skill.clone(),
        }
    }

    pub(super) fn bb(&self) -> &Value {
        &self.skill["bb"]
    }

    /// The radius of the circle the skill picks its targets in (`skill_select_radius`).
    pub(super) fn select_radius(&self, a: &Actor, origin: f64, scaleble: bool) -> f64 {
        skill_select_radius(&self.skill, a, origin, scaleble)
    }

    /// Runs the skill's own timer, which also ends its casts; call it on every tick.
    pub(super) fn tick(&self, a: &mut Actor) {
        tick_skill(a, self.timer, self.init_cooldown);
    }

    /// The cooldown is over, the enemy can cast the skill and has enough SP.
    pub(super) fn available(&self, a: &Actor, now: f64) -> bool {
        skill_timer_out(a, self.timer, self.init_cooldown)
            && can_cast_skill(a, now, self.key)
            && sp(a) >= self.cost - 1e-9
    }

    /// Spends the SP cost and begins a cast of `cast`. Returns its seconds.
    pub(super) fn cast(&self, a: &mut Actor, cast: Cast) -> f64 {
        let seconds = cast.seconds(a);
        let left = sp(a) - self.cost;
        set_sp(a, left);
        begin_skill(a, self.timer, self.cooldown, seconds);
        seconds
    }

    /// The slot whose timer and cast this skill runs on.
    pub(super) fn timer(&self) -> &'static str {
        self.timer
    }
}

/// A skill that replaces a normal strike without changing its attack cycle. SP starts at zero and caps
/// at one skill cost. Silence is checked when the skill is chosen, not when the strike lands.
#[derive(Debug, Default)]
pub(super) struct ChargedStrike {
    sp: f64,
    enhanced: bool,
}

impl ChargedStrike {
    pub(super) fn choose(a: &mut Actor, cost: f64) {
        let silenced = a.flag(Flag::Silence);
        a.content_mut()
            .get_or_default::<Self>()
            .select(cost, silenced);
    }

    pub(super) fn select(&mut self, cost: f64, silenced: bool) {
        self.enhanced = !silenced && self.sp >= cost;
        if self.enhanced {
            self.sp -= cost;
        }
    }

    pub(super) fn selected(a: &Actor) -> bool {
        a.content().get::<Self>().is_some_and(|s| s.enhanced)
    }

    // Ordinary strikes still gain SP during silence.
    pub(super) fn resolve(&mut self, cost: f64) -> bool {
        // The selection belongs to this strike only. A later regular strike
        // can bypass the skill picker while the actor is still standing.
        let enhanced = std::mem::take(&mut self.enhanced);
        if !enhanced {
            self.sp = (self.sp + 1.).min(cost);
        }
        enhanced
    }

    pub(super) fn strike(a: &mut Actor, cost: f64, targets: &[(usize, u32)]) -> bool {
        !targets.is_empty() && a.content_mut().get_or_default::<Self>().resolve(cost)
    }
}
