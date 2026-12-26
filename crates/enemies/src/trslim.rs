use super::*;

const RUN: &str = "ab:run";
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
        let a = b.actor_mut(i);
        // The run starts once and is permanent.
        let running = running(a);
        tick_mode_skill(a, "StartRun", num(skill, "initCooldown", 0.), !running, true);
    }),
    // Unblocked, the slime has no real attack, so the run can start as soon as its own conditions hold.
    attack_turn: Some(|b, i, ability, _| {
        let skill = ability.config::<Value>().unwrap();
        let a = &b.actors()[i];
        if skill.is_null()
            || running(a)
            || !skill_turn::ready(a, "StartRun", num(skill, "initCooldown", 0.))
            || !can_cast_skill(a, b.time(), "StartRun")
            || a.effective_hp_ratio() >= 0.5
        {
            return None;
        }
        {
            let a = b.actor_mut(i);
            // A 1 s wind-up; the run starts as the cast ends.
            let cast = Cast::Clip(1.);
            let seconds = cast.seconds(a);
            begin_skill(a, "StartRun", num(skill, "cooldown", 0.), seconds);
            let bb = &skill["bb"];
            let (speed, free) = (num(bb, "move_speed", 0.), num(bb, "block_free_time", 0.));
            on_skill_event(b, i, "StartRun", cast.seconds(&b.actors()[i]), move |b| {
                // The run also multiplies move speed by `move_speed` for as long as it lasts.
                let mut run = Buff::new(RUN, json!({"moveMul": helpers::final_scaler(speed)}));
                run.persist = true;
                b.actor_mut(i).put(run);
                b.actor_mut(i).switch_enemy_mode(1);
                // Starting the run releases the slime from its blocker and keeps it unblockable for `block_free_time`.
                let mut free_buff = Buff::new("ab:run:free", Value::Null);
                free_buff.left = free;
                free_buff.flags = json!({"unblockable": true});
                b.actor_mut(i).put(free_buff);
                // The slime skips the remaining waits on its route.
                super::helpers::ignore_route_waits(b, i);
            });
            Some(seconds)
        }
    }),
    ..Hooks::EMPTY
};

/// Whether the slime has started its run.
fn running(a: &Actor) -> bool {
    a.buffs().iter().any(|buff| buff.key == RUN)
}
