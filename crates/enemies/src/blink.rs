use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> family::EnemySkill {
    a.enemy_skill("blink")
}

pub(super) fn ready(b: &Battle, i: usize, key: &'static str, skill: &family::EnemySkill) -> bool {
    let e = &b.actors()[i];
    skill.pickable(e)
        && skill_turn::ready(e, key, num(&skill.record, "initCooldown", 0.))
        && can_cast_skill(e, b.time(), key)
}

pub(super) fn cast(b: &mut Battle, i: usize, key: &'static str, s: &Value) {
    begin_skill(b.actor_mut(i), key, num(s, "cooldown", 0.), 0.);
    if let Some((to, leg)) = b.blink_forward_target(i, num(&s["bb"], "dist", 1.5)) {
        blink_state::blink(b, i, move |b| b.land_blink(i, to, leg));
    }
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
        if !ready(b, i, "blink", skill) {
            return None;
        }
        cast(b, i, "blink", &skill.record);
        Some(0.)
    }),
    ..Hooks::EMPTY
};
