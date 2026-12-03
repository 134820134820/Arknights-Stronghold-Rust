use super::helpers::line_target;
use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> (Value, f64) {
    (
        a.skill("CrossBomb").clone(),
        (1. - a.talent_or("DmgResist.damage_resistance", 0.4)).max(0.),
    )
}
pub(super) const HOOKS: Hooks = Hooks {
    incoming: Some(|b, i, a, d| {
        if b.actors()[i].blocker().is_none()
            && matches!(d.kind, DamageType::Phys | DamageType::Arts)
        {
            d.multiplier *= a.config::<(Value, f64)>().unwrap().1;
        }
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let s = &a.config::<(Value, f64)>().unwrap().0;
        if s.is_null()
            || !tick_cooldown(b.actor_mut(i), num(s, "initCooldown", 0.))
            || !b.actors()[i].can_cast_enemy_skill(b.time(), true)
        {
            return;
        }
        let Some(j) = line_target(b, i, 0., 0.) else {
            return;
        };
        let e = &b.actors()[i];
        let t = &b.actors()[j];
        let dx = t.x - e.x;
        let dy = t.y - e.y;
        let sign = |v: f64| if v == 0. { 0. } else { v.signum() };
        let dir = if dy.abs() < 0.5 {
            (sign(dx), 0.)
        } else {
            (0., sign(dy))
        };
        let p = &s["bb"];
        let scale = num(p, "atk_scale", 0.5);
        // projectile_enemy_bdguad (class of review R2): FarthestPointMovement _speed 5, _lifeTime 10, BoomerHitBehaviour
        // _hitPasserby 1 with a 0.3 selector: each shell flies along the aimed line and explodes on the first ally it
        // meets (projectile_range, atk_scale x ATK physical). Rust before: an instant hit on the first ally within 6.
        // [ASSUMED] ATK at the shot; gone after exploding.
        let shot = move |b: &mut Battle| {
            if !b.actors()[i].is_alive() {
                return;
            }
            let amount = b.actors()[i].attack() * scale;
            b.enemy_line_projectile(i, dir, 5., 10., 0.3, move |b, _, x, y| {
                for j in super::helpers::projectile_blast(b, x, y, 1.) {
                    super::helpers::projectile_hit(b, i, j, amount, DamageType::Phys);
                }
                true
            });
        };
        b.actor_mut(i)
            .content_mut()
            .insert(SkillCooldown(num(s, "cooldown", 0.).max(DT)));
        shot(b);
        for n in 1..num(p, "times", 2.).clamp(1., 4.).ceil() as usize {
            b.after_effect(0.3 * n as f64, false, shot);
        }
    }),
    ..Hooks::EMPTY
};
