use super::*;
use simcore_model::{combat::Status, math::hypot};
const CAST: f64 = 2.5;
const RESTORE: f64 = 3.;

pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("CrossAttack").clone()
}
fn direction(delta: f64) -> i32 {
    ((delta + 0.5).floor() as i32).signum()
}
fn aligned(b: &Battle, i: usize, dir: Option<(i32, i32)>) -> Option<usize> {
    let (x, y) = b.actors()[i].position();
    (0..b.actors().len())
        .filter_map(|j| {
            let (tx, ty) = b.actors()[j].position();
            let (dx, dy) = (tx - x, ty - y);
            let dist = hypot(dx, dy);
            (b.enemy_can_target(i, j, true)
                && (dx.abs() < 0.5 || dy.abs() < 0.5)
                && dist <= 6.
                && dir.is_none_or(|d| d == (direction(dx), direction(dy))))
            .then_some((j, dist))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(j, _)| j)
}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let e = battle.actor_mut(i);
        let mut b = Buff::new(stealth::STEALTH_BUFF, Value::Null);
        b.flags = json!({"stealth":true});
        b.persist = true;
        e.put(b);
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let s = a.config::<Value>().unwrap();
        tick_cooldown(b.actor_mut(i), num(s, "initCooldown", 0.));
    }),
    attack_turn: Some(|b, i, a, _| {
        let s = a.config::<Value>().unwrap();
        let e = &b.actors()[i];
        if s.is_null()
            || !e.can_cast_enemy_skill(b.time(), true)
            || e.content()
                .get::<SkillCooldown>()
                .map_or(num(s, "initCooldown", 0.), |v| v.0)
                > 1e-9
        {
            return None;
        }
        let j = aligned(b, i, None)?;
        let t = &b.actors()[j];
        let dir = (direction(t.x - e.x), direction(t.y - e.y));
        let e = b.actor_mut(i);
        e.content_mut()
            // EnemySkill: no cooldown count while the ability casts (SPECIFIED 2.5 s), the full cooldown from its end.
            .insert(SkillCooldown((num(s, "cooldown", 0.) + CAST).max(DT)));
        for (key, flags, left) in [
            ("ab:revealed", json!({"reveal":true}), CAST + RESTORE),
            ("ab:aim", json!({"noMove":true,"disarm":true}), CAST),
        ] {
            let mut f = Buff::new(key, Value::Null);
            f.left = left;
            f.flags = flags;
            e.put(f);
        }
        let (scale, stun) = (num(&s["bb"], "atk_scale", 1.), num(&s["bb"], "stun", 0.));
        b.after_effect(1.4, false, move |b| {
            let e = &b.actors()[i];
            if !e.alive || e.hidden || e.flag(Flag::Stun) || e.flag(Flag::Silence) {
                return;
            }
            let amount = e.attack() * scale;
            let direction = (f64::from(dir.0), f64::from(dir.1));
            b.enemy_line_projectile(i, direction, 5., 10., 0.3, move |b, t, _, _| {
                super::helpers::projectile_hit(b, i, t, amount, DamageType::Arts);
                if stun > 0. && b.actors()[t].alive {
                    b.status(i, t, Status::Stun, stun);
                }
                true
            });
        });
        Some(0.)
    }),
    ..Hooks::EMPTY
};
