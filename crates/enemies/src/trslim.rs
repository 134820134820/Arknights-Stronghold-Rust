use super::*;
pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("StartRun").clone()
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let skill = ability.config::<Value>().unwrap();
        if skill.is_null() {
            return;
        }
        let now = b.time();
        let a = b.actor_mut(i);
        if tick_cooldown(a, num(skill, "initCooldown", 0.))
            && a.can_cast_enemy_skill(now, true)
            && a.effective_hp_ratio() < 0.5
        {
            a.content_mut()
                .insert(SkillCooldown(num(skill, "cooldown", 0.).max(DT)));
            let bb = &skill["bb"];
            // trslim_t[skill]: MOVE_SPEED FINAL_SCALER from move_speed 1.5; ProcessFinalScaler uses v for v >= 0 (x1.5).
            let mut buff = Buff::new(
                "ab:run",
                json!({"moveMul": helpers::final_scaler(num(bb, "move_speed", 0.))}),
            );
            buff.left = num(bb, "block_free_time", 0.);
            buff.flags = json!({"unblockable":true});
            a.put(buff);
            // Prefab Skills/StartRun ActionToOwner (_runActionOnEvent 4): IgnoreAllButMoveCp(_ignore true) on itself, so
            // from then on it does not stop at the route's waits.
            super::helpers::ignore_route_waits(b, i);
        }
    }),
    ..Hooks::EMPTY
};
