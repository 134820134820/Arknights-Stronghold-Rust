use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> Value {
    a.skill("blink").clone()
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let s = a.config::<Value>().unwrap();
        if s.is_null() || !tick_cooldown(b.actor_mut(i), num(s, "initCooldown", 0.)) {
            return;
        }
        let e = &b.actors()[i];
        if e.blocker().is_some() && e.can_cast_enemy_skill(b.time(), true) {
            b.actor_mut(i)
                .content_mut()
                .insert(SkillCooldown(num(s, "cooldown", 0.).max(DT)));
            let _ = b.blink_enemy_forward(i, num(&s["bb"], "dist", 1.5));
        }
    }),
    ..Hooks::EMPTY
};
