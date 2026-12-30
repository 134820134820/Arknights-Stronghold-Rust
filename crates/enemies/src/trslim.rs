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
        let (running, casting) = (running(a), skill_casting(a, "StartRun"));
        tick_mode_skill(a, "StartRun", num(skill, "initCooldown", 0.), !running, true);
        if casting && !skill_casting(a, "StartRun") && a.is_alive() {
            run(a, &skill["bb"]);
        }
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
            on_skill_event(b, i, "StartRun", seconds, move |b| super::helpers::ignore_route_waits(b, i));
            Some(seconds)
        }
    }),
    ..Hooks::EMPTY
};

/// Whether the slime has started its run.
fn running(a: &Actor) -> bool {
    a.buffs().iter().any(|buff| buff.key == RUN)
}

fn run(a: &mut Actor, bb: &Value) {
    let mut run = Buff::new(RUN, json!({"moveMul": helpers::final_scaler(num(bb, "move_speed", 0.))}));
    run.persist = true;
    a.put(run);
    a.switch_enemy_mode(1);
    let mut free = Buff::new("ab:run:free", Value::Null);
    free.left = num(bb, "block_free_time", 0.);
    free.flags = json!({"unblockable": true});
    a.put(free);
}
