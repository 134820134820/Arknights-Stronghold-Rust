use super::helpers::{cross_direction, cross_target};
use super::*;

const BOLT_SPEED: f64 = 5.;

/// Faster attacks shorten both the delay before
/// the first bolt and the cast itself. Slow attacks
/// never stretch them beyond their base times.
fn bolt(b: &mut Battle, source: usize, dx: f64, dy: f64) {
    // The bolt flies straight at five tiles per second for
    // up to ten seconds. Every 0.03 s it checks for an ally
    // within 0.3 tiles. The first contact consumes the bolt
    // and deals physical damage equal to its launch ATK.
    let amount = b.actors()[source].attack();
    b.enemy_line_projectile(
        source,
        (dx, dy),
        BOLT_SPEED,
        BOLT_LIFE,
        HIT_RADIUS,
        move |b, j, _, _| {
            super::helpers::projectile_hit(b, source, j, amount, DamageType::Phys);
            // A bolt stops as soon as
            // it hits its first target.
            true
        },
    );
}

const BOLT_LIFE: f64 = 10.;
const FIRST_BOLT: f64 = 31. / 30.;
const CAST: f64 = 47. / 30.;
const HIT_RADIUS: f64 = 0.3;

pub(super) fn read(input: AbilityInput<'_>) -> family::EnemySkill {
    input.enemy_skill("CrossAttack")
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        let skill = &ability.config::<family::EnemySkill>().unwrap().record;
        if !skill.is_null() {
            tick_skill(battle.actor_mut(source), "CrossAttack", num(skill, "initCooldown", 0.));
        }
    }),
    attack_turn: Some(|battle, source, ability, _| {
        let picked = ability.config::<family::EnemySkill>().unwrap();
        let skill = &picked.record;
        let actor = &battle.actors()[source];
        let left = skill_timer(actor, "CrossAttack").unwrap_or(num(skill, "initCooldown", 0.));
        if skill.is_null()
            || left > 1e-9
            || !picked.pickable(actor)
            || !can_cast_skill(actor, battle.time(), "CrossAttack")
        {
            return None;
        }
        let target = cross_target(battle, source)?;
        let (dx, dy) = cross_direction(battle, source, target);
        let (dx, dy) = (f64::from(dx), f64::from(dy));
        // Attack speed and 迟钝 scale the whole animation, so the first bolt and the ones after it move with it.
        let clip = Cast::AttackSpeed { clip: CAST, max_scale: Some(1.) };
        let actor = battle.actor_mut(source);
        let cast = clip.seconds(actor);
        begin_skill(actor, "CrossAttack", num(skill, "cooldown", 0.), cast);
        // Fire three straight bolts 0.1 s apart.
        // Each travels at five tiles per second and deals
        // 100% ATK physical damage to the first ally within
        // 0.3 tiles of its path. The simulation cancels
        // unlaunched bolts on stun, silence or death.
        for n in 0..3 {
            // The 0.1 s between bolts scales with the animation.
            let at = clip.at(&battle.actors()[source], FIRST_BOLT + f64::from(n) * 0.1);
            on_skill_event(battle, source, "CrossAttack", at, move |b| bolt(b, source, dx, dy));
        }
        Some(cast)
    }),
    ..Hooks::EMPTY
};
