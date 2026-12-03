use super::*;

const TAKEOFF: &str = "ab:takeoff";

pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("TakeOff").clone()
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        let Some(skill) = ability.config::<Value>().filter(|s| !s.is_null()) else {
            return;
        };
        let now = battle.time();
        let actor = battle.actor_mut(source);
        if !tick_cooldown(actor, num(skill, "initCooldown", 0.))
            || actor.blocker().is_none()
            || !actor.can_cast_enemy_skill(now, false)
        {
            return;
        }
        actor
            .content_mut()
            .insert(SkillCooldown(num(skill, "cooldown", 0.)));
        let bb = &skill["bb"];
        let mut flight = Buff::new(
            TAKEOFF,
            json!({"movePct": num(bb, "balloon_s[fly].move_speed", 0.)}), // MULTIPLIER
        );
        flight.left = num(bb, "duration", 0.);
        flight.flags = json!({"unblockable": true, "float": true, "noDisplace": true});
        actor.put(flight);
        let mut brake = Buff::new("ab:takeoffBrake", json!({"moveMul": 0.1}));
        brake.left = 1.5;
        actor.put(brake);
    }),
    buff_expired: Some(|battle, source, _, key| {
        let actor = battle.actor_mut(source);
        if key == TAKEOFF && actor.is_alive() {
            let mut brake = Buff::new("ab:landing", json!({"moveMul": 0.1}));
            brake.left = 1.333;
            brake.flags = json!({"unblockable": true});
            actor.put(brake);
        }
    }),
    ..Hooks::EMPTY
};
