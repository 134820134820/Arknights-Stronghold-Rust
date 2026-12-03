use super::*;
pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("BornBugs").clone()
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    requires_child: true,
    tick: Some(|b, i, a| {
        let s = a.config::<Value>().unwrap();
        let now = b.time();
        let e = b.actor_mut(i);
        if s.is_null()
            || !tick_cooldown(e, num(s, "initCooldown", 0.))
            || !e.can_cast_enemy_skill(now, false)
        {
            return;
        }
        e.content_mut()
            .insert(SkillCooldown(num(s, "cooldown", 0.).max(DT)));
        let (x, y) = e.position();
        for n in 0..3 {
            b.spawn_child_at(
                i,
                x + (f64::from(n) - 1.) * 0.2,
                y,
                WaveChildSpawn {
                    counted: true,
                    ..Default::default()
                },
            );
        }
    }),
    ..Hooks::EMPTY
};
