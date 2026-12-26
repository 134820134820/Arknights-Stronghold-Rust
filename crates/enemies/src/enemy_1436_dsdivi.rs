// The first time its HP ratio falls below the threshold, unless it is silenced or is itself a split copy, it
// casts a split, once per life. It cannot be moved during the cast. As the cast ends, a copy with the same HP
// ratio joins its route. A cast interrupted by stun, freeze, a push or death splits nothing. If it cannot act
// when the threshold is crossed, the next hit tries again.
use super::*;

/// Length of the split cast in seconds; the copy appears as it ends.
const SPLIT_CLIP: f64 = 55. / 30.;

/// The listener has fired: the split cast began.
#[derive(Debug)]
struct Split;

#[derive(Clone, Debug)]
pub(super) struct Params {
    threshold: f64,
    bound: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        threshold: input.talent_or("0.hp_ratio", 0.5),
        // The split uses the skill's offset limit
        // when supplied, otherwise 1.2 tiles.
        bound: num(input.record, "offsetBound", 1.2),
    }
}

/// The split as its cast ends: a copy at a random offset, with the enemy's HP ratio of that moment.
fn split(battle: &mut Battle, source: usize, bound: f64) {
    let actor = &battle.actors()[source];
    let ratio = actor.effective_hp_ratio();
    // Draw the horizontal and vertical offsets
    // independently. If the resulting position is
    // unreachable, spawn the copy at its parent's position.
    let (x, y) = actor.position();
    let px = x + (battle.rng_draw() * 2. - 1.) * bound;
    let py = y + (battle.rng_draw() * 2. - 1.) * bound;
    let (x, y) = if battle.ground_at(px, py) { (px, py) } else { (x, y) };
    battle.spawn_child_at(source, x, y, WaveChildSpawn { hp_ratio: Some(ratio), ..battle.walking_child() });
}

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    supports_child: true,
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..EnemyAttackProfile::default()
    }),
    // Ends the split cast on its last frame or as it is interrupted.
    tick: Some(|battle, i, _| {
        tick_skill(battle.actor_mut(i), "0", 0.);
    }),
    taken: Some(|battle, source, ability, _, _| {
        let Some(&Params { threshold, bound }) = ability.config::<Params>() else {
            return;
        };
        let now = battle.time();
        let actor = battle.actor_mut(source);
        if !actor.is_alive()
            || actor.flag(Flag::Silence)
            || actor.child_key().is_none()
            || actor.content().get::<Split>().is_some()
            || actor.effective_hp_ratio() >= threshold
            || !can_cast_skill(actor, now, "0")
        {
            return;
        }
        actor.content_mut().insert(Split);
        // The split interrupts a basic attack under way.
        interrupt_casts(actor);
        let cast = Cast::Clip(SPLIT_CLIP).seconds(actor);
        begin_skill(actor, "0", 0., cast);
        on_skill_event(battle, source, "0", cast, move |battle| split(battle, source, bound));
    }),
    ..Hooks::EMPTY
};
