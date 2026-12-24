// The siege unit starts with a 5 s cooldown and
// has a 10 s cooldown between casts. Silence
// prevents the volley. With no commander present
// it fires three physical missiles 0.2 s apart,
// each for 70% of launch ATK. At each shot,
// choose a ground target within its range by
// attack priority, excluding the targets already
// shot this volley until none is left. Each missile
// falls 0.6 s after launch on every opposing ground
// unit within 1.1 tiles of where its target stood.
use super::*;

/// The skill has no range of its own, so it reaches the enemy's range radius (skill_select_radius).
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

fn ground_targets(battle: &Battle, source: usize, radius: f64, shot: &[usize]) -> Vec<usize> {
    battle
        .enemy_skill_targets(source, radius)
        .into_iter()
        .filter(|&j| !battle.actors()[j].is_flying() && !shot.contains(&j))
        .collect()
}

/// Each missile of a volley picks a target not shot yet; once every candidate has been shot, the list
/// is cleared and selection starts over.
fn next_target(battle: &mut Battle, source: usize, radius: f64) -> Option<usize> {
    let shot = battle.actors()[source].content().get::<Shot>().map_or(vec![], |s| s.0.clone());
    let next = match ground_targets(battle, source, radius, &shot).first() {
        Some(&next) => next,
        None => {
            battle.actor_mut(source).content_mut().insert(Shot::default());
            *ground_targets(battle, source, radius, &[]).first()?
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
    let amount = battle.actors()[source].attack() * scale;
    battle.after_effect(FALL, false, move |battle| strike(battle, source, target, (x, y), amount));
}

fn strike(battle: &mut Battle, source: usize, target: usize, (x, y): (f64, f64), amount: f64) {
    let mut hit: Vec<usize> = helpers::area_allies(battle, Some(source), x, y, BLAST)
        .filter(|&j| !battle.actors()[j].is_flying())
        .collect();
    if battle.actors()[target].is_alive() && !hit.contains(&target) {
        hit.insert(0, target);
    }
    for j in hit {
        helpers::enemy_hit(
            battle,
            Some(source),
            j,
            amount,
            DamageType::Phys,
            &["skyProjectile"],
        );
    }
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
    if ground_targets(battle, source, select, &[]).is_empty() {
        return None;
    }
    // The volley begins LEAD after the skill: the first missile launches 0.833 seconds into it and the others follow
    // 0.2 seconds apart, each choosing its own target when fired. The shooter stands still until the volley ends at
    // 2.233 seconds, then starts its full cooldown.
    let actor = battle.actor_mut(source);
    // The volley's clip stretches when the enemy is slowed.
    let volley = Cast::Clip(CAST);
    let first = LEAD + volley.at(actor, EVENT);
    let seconds = LEAD + volley.seconds(actor);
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
const LEAD: f64 = 3. * DT;

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    attack_turn: Some(attack_turn),
    ..Hooks::EMPTY
};
