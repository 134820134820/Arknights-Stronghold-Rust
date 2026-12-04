// The siege unit starts with a 5 s cooldown
// and has a 10 s cooldown between casts.
// Silence prevents the volley. With no commander
// present it fires two physical missiles 0.2 s apart,
// each for 70% of launch ATK. At each shot,
// choose a ground target within one tile by
// attack priority, excluding the first target
// from the second shot. The simulation resolves
// impact immediately and hits every opposing
// ground unit within 1.1 tiles of the target.
use super::*;

const SELECT_RADIUS: f64 = 1.; // Radius for choosing a missile target.
const BLAST: f64 = 1.1; // projectile collider.
const DELTA: f64 = 0.2; // Delay between missiles.
const SHOTS: usize = 2; // Missiles per cast without a commander.

#[derive(Debug)]
pub(super) struct Params {
    cooldown: f64,
    initial: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("SkyProjectile");
    Params {
        cooldown: num(skill, "cooldown", 10.),
        initial: num(skill, "initCooldown", 5.),
        scale: num(&skill["bb"], "atk_scale", 0.7),
    }
}

fn ground_targets(battle: &Battle, source: usize, shot: &[usize]) -> Vec<usize> {
    battle
        .enemy_skill_targets(source, SELECT_RADIUS)
        .into_iter()
        .filter(|&j| !battle.actors()[j].is_flying() && !shot.contains(&j))
        .collect()
}

fn missile(battle: &mut Battle, source: usize, target: usize, scale: f64) {
    let (x, y) = battle.actors()[target].position();
    let amount = battle.actors()[source].attack() * scale;
    let hit: Vec<usize> = helpers::area_allies(battle, Some(source), x, y, BLAST)
        .filter(|&j| !battle.actors()[j].is_flying())
        .collect();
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
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let now = battle.time();
    let actor = battle.actor_mut(source);
    if !tick_cooldown(actor, p.initial) || !actor.can_cast_enemy_skill(now, true) {
        return;
    }
    if ground_targets(battle, source, &[]).is_empty() {
        return;
    }
    let actor = battle.actor_mut(source);
    actor.content_mut().insert(SkillCooldown(f64::INFINITY));
    // A new cast starts a fresh exclusion list (review: an interrupted cast must not carry its targets over).
    actor.content_mut().insert(Shot::default());
    let mut stand = Buff::new("ab:uareapCast", Value::Null);
    stand.left = CAST;
    stand.flags = json!({"noMove": true});
    actor.put(stand);
    let (scale, cooldown) = (p.scale, p.cooldown);
    battle.after_effect(CAST, false, move |b| {
        b.actor_mut(source)
            .content_mut()
            .insert(SkillCooldown(cooldown.max(DT)));
    });
    for k in 0..SHOTS {
        battle.after_effect(EVENT + DELTA * k as f64, false, move |b| {
            if !b.actors()[source].is_alive()
                || !b.actors()[source].can_cast_enemy_skill(b.time(), true)
            {
                // Interrupted: this cast is over, so its targets no longer count.
                b.actor_mut(source).content_mut().insert(Shot::default());
                return;
            }
            let shot = b.actors()[source]
                .content()
                .get::<Shot>()
                .map_or(vec![], |s| s.0.clone());
            if let Some(&next) = ground_targets(b, source, &shot).first() {
                b.actor_mut(source)
                    .content_mut()
                    .get_or_default::<Shot>()
                    .0
                    .push(next);
                missile(b, source, next, scale);
            }
            if k + 1 == SHOTS {
                b.actor_mut(source)
                    .content_mut()
                    .get_or_default::<Shot>()
                    .0
                    .clear();
            }
        });
    }
}

/// Exclude targets already chosen during this volley.
#[derive(Debug, Default)]
struct Shot(Vec<usize>);

/// Duration of the volley and time of its first shot.
const CAST: f64 = 2.233;
const EVENT: f64 = 0.833;

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    ..Hooks::EMPTY
};
