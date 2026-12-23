use super::helpers::{cross_direction, cross_target};
use super::*;
use simcore_model::combat::Status;
/// Fixed cast length, whatever the attack speed.
const CAST: f64 = 2.5;
const RESTORE: f64 = 3.;

pub(super) fn read(input: AbilityInput<'_>) -> family::EnemySkill {
    input.enemy_skill("CrossAttack")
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
        let s = &a.config::<family::EnemySkill>().unwrap().record;
        tick_skill(b.actor_mut(i), "CrossAttack", num(s, "initCooldown", 0.));
    }),
    attack_turn: Some(|b, i, a, _| {
        let skill = a.config::<family::EnemySkill>().unwrap();
        let s = &skill.record;
        let e = &b.actors()[i];
        // CrossAttack is of the ATTACK family only: a blocked raider fights its blocker with its melee Combat.
        if s.is_null()
            || !skill.pickable(e)
            || !can_cast_skill(e, b.time(), "CrossAttack")
            || skill_timer(e, "CrossAttack").unwrap_or(num(s, "initCooldown", 0.))
                > 1e-9
        {
            return None;
        }
        let j = cross_target(b, i)?;
        let dir = cross_direction(b, i, j);
        let e = b.actor_mut(i);
        begin_skill(e, "CrossAttack", num(s, "cooldown", 0.), Cast::Specified(CAST).seconds(e));
        // Starting the attack breaks stealth
        // immediately. The attack lasts 2.5 seconds
        // and stealth takes another three seconds
        // to return after the last attacking frame.
        for (key, flags, left) in [
            ("ab:revealed", json!({"reveal":true}), CAST + RESTORE),
            ("ab:aim", json!({"disarm":true}), CAST),
        ] {
            let mut f = Buff::new(key, Value::Null);
            f.left = left;
            f.flags = flags;
            e.put(f);
        }
        let (scale, stun) = (num(&s["bb"], "atk_scale", 1.), num(&s["bb"], "stun", 0.));
        // The closing clip (1.1 s) ends the 2.5 s cast and looses the bolt 0.067 s in,
        // so 1.467 s into the cast.
        on_skill_event(b, i, "CrossAttack", CAST - 33. / 30. + 2. / 30., move |b| {
            let e = &b.actors()[i];
            // The bolt travels straight at five tiles per second
            // for up to ten seconds. It strikes the first ally
            // within 0.3 tiles of its path using launch ATK.
            let amount = e.attack() * scale;
            let direction = (f64::from(dir.0), f64::from(dir.1));
            b.enemy_line_projectile(i, direction, 5., 10., 0.3, move |b, t, _, _| {
                super::helpers::projectile_hit(b, i, t, amount, DamageType::Arts);
                if stun > 0. && b.actors()[t].alive {
                    b.status(i, t, Status::Stun, stun);
                }
                // Remove the bolt on its first hit
                // so it cannot damage another ally.
                true
            });
        });
        Some(0.)
    }),
    ..Hooks::EMPTY
};
