use super::*;

const BOMB_SPEED: f64 = 5.;
const BOMB_LIFE: f64 = 10.;
/// The arrival HitBehaviour's CircleCollider (not the blackboard projectile_range 1.1).
const BLAST: f64 = 1.;
const BOMB_AT: f64 = 0.567;
const D2L: f64 = 1.467;

#[derive(Debug)]
pub(super) struct Bomb {
    scale: f64,
    speed: f64,
    mass: f64,
}
#[derive(Debug)]
struct Thrown;

pub(super) fn read(input: AbilityInput<'_>) -> Bomb {
    let bb = &input.skill("Bomb")["bb"];
    Bomb {
        scale: num(bb, "atk_scale", 2.),
        speed: input.talent_or("Light.move_speed", 0.),
        mass: input.talent_or("Light.mass_level", 0.),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    taken: Some(|battle, source, ability, _, _| {
        let actor = battle.actor_mut(source);
        if !actor.is_alive()
            || actor.blocker().is_some()
            || actor.flag(Flag::Silence)
            || actor.content().get::<Thrown>().is_some()
        {
            return;
        }
        actor.content_mut().insert(Thrown);
        let p = ability.config::<Bomb>().unwrap();
        let (scale, speed, mass) = (p.scale, p.speed, p.mass);
        let k = (battle.actors()[source].interval() / D2L).clamp(0.1, 1.);
        let mut d2l = Buff::new("reg:boomerD2L", Value::Null);
        d2l.left = D2L * k;
        d2l.flags = json!({"disarm": true});
        battle.actor_mut(source).put(d2l);
        battle.after_effect(D2L * k, false, move |b| {
            if b.actors()[source].is_alive() {
                let mut light =
                    Buff::new("reg:light", json!({"moveFlat": speed, "massFlat": mass}));
                light.persist = true;
                b.actor_mut(source).put(light);
            }
        });
        battle.after_effect(BOMB_AT * k, false, move |battle| {
            if !battle.actors()[source].is_alive() {
                return;
            }
            let amount = battle.actors()[source].attack() * scale;
            // projectile_enemy_boomer: SectorFarthestPointMovement with a constant direction, _speed 5, _lifeTime 10;
            // BoomerHitBehaviour _hitPasserby 1 with a 0.3 selector: it flies on and explodes on the first ally it meets,
            // atk_scale x ATK physical to the allies within projectile_range (HitBehaviour, ignoreTargetFree 0).
            // [ASSUMED] the bomb is gone after its explosion; the ATK at launch.
            for (dx, dy) in [(0., -1.), (0., 1.), (-1., 0.), (1., 0.)] {
                battle.enemy_line_projectile(
                    source,
                    (dx, dy),
                    BOMB_SPEED,
                    BOMB_LIFE,
                    0.3,
                    move |b, _, x, y| {
                        for i in super::helpers::projectile_blast(b, x, y, BLAST) {
                            super::helpers::projectile_hit(b, source, i, amount, DamageType::Phys);
                        }
                        true
                    },
                );
            }
        });
    }),
    ..Hooks::EMPTY
};
