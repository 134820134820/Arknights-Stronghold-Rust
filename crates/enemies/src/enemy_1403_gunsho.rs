use super::helpers::line_target;
use super::*;

const BOLT_SPEED: f64 = 5.;

/// The cast whose bolts may still leave: its start and when its last bolt is due (cleared when interrupted).
#[derive(Debug)]
struct Volley(f64, f64);

fn clip_scale(actor: &Actor) -> f64 {
    (actor.interval() / CAST).clamp(0.1, 1.)
}

fn bolt(b: &mut Battle, source: usize, dx: f64, dy: f64, cast: f64) {
    let now = b.time();
    let live = b.actors()[source]
        .content()
        .get::<Volley>()
        .is_some_and(|v| v.0 == cast);
    if !live {
        return;
    }
    if !b.actors()[source].can_cast_enemy_skill(now, true) {
        b.actor_mut(source)
            .content_mut()
            .insert(Volley(f64::NAN, 0.));
        return;
    }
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
            true
        },
    );
}

const BOLT_LIFE: f64 = 10.;
const FIRST_BOLT: f64 = 1.033;
const CAST: f64 = 1.567;
const HIT_RADIUS: f64 = 0.3;

pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("CrossAttack").clone()
}

fn sign(value: f64) -> f64 {
    if value == 0. { 0. } else { value.signum() }
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        let skill = ability.config::<Value>().unwrap();
        if !skill.is_null() {
            tick_cooldown(battle.actor_mut(source), num(skill, "initCooldown", 0.));
        }
        let now = battle.time();
        let actor = battle.actor_mut(source);
        if let Some(&Volley(cast, until)) = actor.content().get::<Volley>()
            && !cast.is_nan()
            && now < until + 1e-9
            && !actor.can_cast_enemy_skill(now, true)
        {
            actor.content_mut().insert(Volley(f64::NAN, 0.));
        }
    }),
    attack_turn: Some(|battle, source, ability, _| {
        let skill = ability.config::<Value>().unwrap();
        let actor = &battle.actors()[source];
        let left = actor
            .content()
            .get::<SkillCooldown>()
            .map_or(num(skill, "initCooldown", 0.), |cd| cd.0);
        if skill.is_null()
            || left > 1e-9
            || actor.blocker().is_some()
            || !actor.can_cast_enemy_skill(battle.time(), true)
        {
            return None;
        }
        let target = line_target(battle, source, 0., 0.)?;
        let (x, y) = battle.actors()[source].position();
        let (tx, ty) = battle.actors()[target].position();
        let (dx, dy) = if (ty - y).abs() < 0.5 {
            (sign(tx - x), 0.)
        } else {
            (0., sign(ty - y))
        };
        let k = clip_scale(&battle.actors()[source]);
        battle
            .actor_mut(source)
            .content_mut()
            // Cooldown starts at cast end and stays paused throughout the cast.
            .insert(SkillCooldown(
                (num(skill, "cooldown", 0.) + CAST * k).max(DT),
            ));
        // Fire three straight bolts 0.1 s apart.
        // Each travels at five tiles per second and deals
        // 100% ATK physical damage to the first ally within
        // 0.3 tiles of its path. The simulation cancels
        // unlaunched bolts on stun, silence or death.
        let cast = battle.time();
        let last = cast + FIRST_BOLT * k + 0.2;
        battle
            .actor_mut(source)
            .content_mut()
            .insert(Volley(cast, last));
        for n in 0..3 {
            battle.after_effect(FIRST_BOLT * k + f64::from(n) * 0.1, false, move |b| {
                bolt(b, source, dx, dy, cast)
            });
        }
        Some(CAST * k)
    }),
    ..Hooks::EMPTY
};
