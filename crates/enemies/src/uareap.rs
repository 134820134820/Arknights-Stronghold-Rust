// The siege unit starts with a 5 s cooldown and
// has a 10 s cooldown between casts. Silence
// prevents the volley. With no commander present
// it fires three physical missiles 0.2 s apart,
// each for 70% of ATK. At each shot,
// choose the ground target within its range of
// the highest taunt, then the latest deployed,
// whoever blocks it, excluding the targets already
// shot this volley until none is left. Each missile
// falls 0.6 s after launch on every opposing ground
// unit within 1.1 tiles of where its target stood.
use super::*;

/// The skill reaches the enemy's range radius (skill_select_radius).
const SELECTOR: f64 = 1.;
const BLAST: f64 = 1.1; // projectile collider.
const DELTA: f64 = 0.2; // Seconds between missiles.
/// Missiles per cast.
const SHOTS: usize = 3;

#[derive(Clone, Debug)]
pub(super) struct Params {
    cooldown: f64,
    initial: f64,
    scale: f64,
    skill: Value,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("SkyProjectile");
    Params {
        cooldown: num(skill, "cooldown", 10.),
        initial: num(skill, "initCooldown", 5.),
        scale: num(&skill["bb"], "atk_scale", 0.7),
        skill: skill.clone(),
    }
}

fn ground_target(battle: &Battle, source: usize, radius: f64, shot: &[usize]) -> Option<usize> {
    let mut targets = battle.enemy_skill_targets(source, radius);
    targets.retain(|&j| !battle.actors()[j].is_flying() && !shot.contains(&j));
    helpers::by_hatred_alone(battle, &mut targets);
    targets.first().copied()
}

/// Each missile of a volley picks a target not shot yet; once every candidate has been shot, the list
/// is cleared and selection starts over.
fn next_target(battle: &mut Battle, source: usize, radius: f64) -> Option<usize> {
    let shot = battle.actors()[source].content().get::<Shot>().map_or(vec![], |s| s.0.clone());
    let next = match ground_target(battle, source, radius, &shot) {
        Some(next) => next,
        None => {
            battle.actor_mut(source).content_mut().insert(Shot::default());
            ground_target(battle, source, radius, &[])?
        }
    };
    battle.actor_mut(source).content_mut().get_or_default::<Shot>().0.push(next);
    Some(next)
}

/// The missile strikes 0.6 s after launch where its target stood at launch. The target itself is always
/// hit, wherever it went.
const FALL: f64 = 0.6;

fn missile(battle: &mut Battle, source: usize, target: usize, scale: f64) {
    let (x, y) = battle.actors()[target].position();
    let shot = battle.payload(source);
    let lock = battle.deployed_ref(target);
    battle.after_effect(FALL, false, move |b| {
        let mut hit: Vec<_> = helpers::area_allies(b, shot.source(b), x, y, BLAST)
            .filter(|&j| !b.actors()[j].is_flying())
            .collect();
        if let Some(j) = lock.live(b).filter(|j| !hit.contains(j)) {
            hit.insert(0, j);
        }
        for j in hit {
            helpers::missile(b, shot, j, scale, DamageType::Phys);
        }
    });
}

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    if let Some(p) = ability.config::<Params>() {
        tick_skill(battle.actor_mut(source), "SkyProjectile", p.initial);
    }
}

/// The cast needs a ground target in range.
fn attack_turn(battle: &mut Battle, source: usize, ability: &EnemyAbility, _: bool) -> Option<f64> {
    let p = ability.config::<Params>()?;
    let actor = &battle.actors()[source];
    if !skill_turn::ready(actor, "SkyProjectile", p.initial) || !can_cast_skill(actor, battle.time(), "SkyProjectile") {
        return None;
    }
    let select = skill_select_radius(&p.skill, actor, SELECTOR, true);
    ground_target(battle, source, select, &[])?;
    // The volley begins LEAD after the skill: the first missile launches 0.833 seconds into it and the others follow
    // 0.2 seconds apart, each choosing its own target when fired. The shooter stands still until the volley ends at
    // 2.233 seconds, then starts its full cooldown.
    let actor = battle.actor_mut(source);
    // The volley's clip stretches when the enemy is slowed.
    let volley = Cast::Clip(CAST);
    let lead = LEAD * actor.dt();
    let first = lead + volley.at(actor, EVENT);
    let seconds = lead + volley.seconds(actor);
    begin_skill(actor, "SkyProjectile", p.cooldown, seconds);
    // Each cast starts with an empty exclusion list, even after an interruption.
    actor.content_mut().insert(Shot::default());
    let scale = p.scale;
    for k in 0..SHOTS {
        on_skill_event(battle, source, "SkyProjectile", first + DELTA * k as f64, move |b| {
            if let Some(next) = next_target(b, source, select) {
                missile(b, source, next, scale);
            }
        });
    }
    Some(seconds)
}

/// Exclude targets already chosen during this volley.
#[derive(Debug, Default)]
struct Shot(Vec<usize>);

/// Duration of the volley and time of its first shot.
const CAST: f64 = 67. / 30.;
const EVENT: f64 = 25. / 30.;
/// The volley starts three frames after the skill.
const LEAD: f64 = 3.;

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    attack_turn: Some(attack_turn),
    ..Hooks::EMPTY
};
