// The food terminal starts with a 3 s cooldown and
// normally summons every 5 s of cooldown. Silence prevents
// the cast. A successful cast spawns one cart on the
// terminal's route at its position, offset by -0.05 on
// the vertical axis. The cart appears without an added
// delay and skips route waits. The terminal attacks its
// blocker in melee but cannot attack while free. The
// simulation excludes summoned carts from wave totals.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    cooldown: f64,
    initial: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("Spawn");
    Params {
        cooldown: num(skill, "cooldown", 5.),
        initial: num(skill, "initCooldown", 3.),
    }
}

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    if let Some(p) = ability.config::<Params>() {
        tick_skill(battle.actor_mut(source), "Spawn", p.initial);
    }
}

/// Unblocked, the terminal can summon as soon as the skill is ready. Blocked, the summon waits for its
/// melee attack to be due and takes its place.
fn attack_turn(battle: &mut Battle, source: usize, ability: &EnemyAbility, _: bool) -> Option<f64> {
    let p = ability.config::<Params>()?;
    let actor = &battle.actors()[source];
    if !skill_turn::ready(actor, "Spawn", p.initial) || !can_cast_skill(actor, battle.time(), "Spawn") {
        return None;
    }
    // The summon appears 0.9 seconds
    // into the 2.5-second cast. The
    // terminal waits until the whole
    // cast finishes before it starts
    // counting the next cooldown.
    let actor = battle.actor_mut(source);
    let seconds = Cast::Clip(CAST).seconds(actor);
    // the clip's event moves with its rate (迟钝 included)
    let summon_at = Cast::Clip(CAST).at(actor, SUMMON_AT);
    begin_skill(actor, "Spawn", p.cooldown, seconds);
    // A terminal interrupted before the summon produces no cart.
    on_skill_event(battle, source, "Spawn", summon_at, move |battle| {
        let (x, y) = battle.actors()[source].position();
        if let Some(child) = battle.spawn_child_at(source, x, y - 0.05, WaveChildSpawn::default()) {
            // A cart skips route waits throughout its lifetime.
            super::helpers::ignore_route_waits(battle, child);
        }
    });
    Some(seconds)
}

/// Duration of the cast and time at which the cart appears.
const CAST: f64 = 2.5;
const SUMMON_AT: f64 = 0.9;

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    tick: Some(tick),
    attack_turn: Some(attack_turn),
    ..Hooks::EMPTY
};
