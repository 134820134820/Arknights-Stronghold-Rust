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
    // projectile_enemy_gunsho: SimpleProjectile _lifeTime 10, FarthestPointMovement _speed 5 (straight on in the cast's
    // direction, not homing), SelectorHitBehaviour _interval 0.03 _hitPasserby 1, selector 0.3 radius, _maxHitNum 1
    // with _stopAfterMaxHit 1: the first ally it meets takes 100% ATK physical and the bolt is gone.
    // [ASSUMED] the ATK at launch.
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
            // EnemySkill: no cooldown count while the ability casts, the full cooldown from the cast end (decomp5ah).
            .insert(SkillCooldown(
                (num(skill, "cooldown", 0.) + CAST * k).max(DT),
            ));
        // Prefab enemy_1403_gunsho Skills/CrossAttack: MultiRangedAttack, _additionalTimes 2 and _triggerDelta 0.1, so
        // three projectile_enemy_gunsho 0.1 s apart; each flies at speed 5 (FarthestPointMovement) and hits the first
        // ally on its line (SelectorHitBehaviour 0.3, _maxHitNum 1) for 100% ATK physical. A stun, silence or death
        // before a bolt leaves cancels it ([ASSUMED] like any EnemySkill interrupt). [NOT READ] the cast's standing
        // time (animation length).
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
