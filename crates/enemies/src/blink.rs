use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> family::EnemySkill {
    a.enemy_skill("blink")
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let s = &a.config::<family::EnemySkill>().unwrap().record;
        if !s.is_null() {
            tick_skill(b.actor_mut(i), "blink", num(s, "initCooldown", 0.));
        }
    }),
    // Blink is only used in melee: it is cast on the blocker in place of a ready attack.
    attack_turn: Some(|b, i, a, _| {
        let skill = a.config::<family::EnemySkill>().unwrap();
        let s = &skill.record;
        let e = &b.actors()[i];
        if s.is_null()
            || !skill_turn::ready(e, "blink", num(s, "initCooldown", 0.))
            || !skill.pickable(e)
            || !can_cast_skill(e, b.time(), "blink")
        {
            return None;
        }
        // The cast is counted as instant. It blinks forward by `dist`, unless the spot ahead is not passable.
        begin_skill(b.actor_mut(i), "blink", num(s, "cooldown", 0.), 0.);
        if let Some(to) = b.blink_forward_target(i, num(&s["bb"], "dist", 1.5)) {
            blink_state::blink(b, i, to);
        }
        Some(0.)
    }),
    ..Hooks::EMPTY
};
