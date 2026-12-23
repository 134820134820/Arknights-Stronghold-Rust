// When damaged while unblocked, the hunter can blink toward its attacker. It starts ready and each
// blink starts a 30 s cooldown. Silence does not prevent the blink. It lands on the walkable tile
// closest to a living attacker, ties broken by row then column, never on the route end, and resumes
// its route from there. The blink interrupts the current action, clears palsy and makes the main
// attack ready again.
use super::*;

const COOLDOWN: &str = "enemy_shkrbt_cooldown";

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    let blink = input.skill("Blink");
    num(&blink["bb"], "cooldown", num(blink, "cooldown", 30.))
}

fn nearest_tile(battle: &Battle, from: (f64, f64), exit: Option<(i32, i32)>) -> Option<(f64, f64)> {
    let (r0, c0) = ((from.1 + 0.5).floor() as i32, (from.0 + 0.5).floor() as i32);
    let mut best: Option<((i32, i32), f64)> = None;
    for dr in -6..=6 {
        for dc in -6..=6 {
            let (r, c) = (r0 + dr, c0 + dc);
            if Some((r, c)) == exit || !battle.ground_at(f64::from(c), f64::from(r)) {
                continue;
            }
            let d = simcore_model::math::hypot(f64::from(c) - from.0, f64::from(r) - from.1);
            if best.is_none_or(|(_, bd)| d < bd - 1e-9) {
                best = Some(((r, c), d));
            }
        }
    }
    best.map(|((r, c), _)| (f64::from(c), f64::from(r)))
}

pub(super) const HOOKS: Hooks = Hooks {
    taken: Some(|battle, i, ability, event, _| {
        let Some(&cooldown) = ability.config::<f64>() else {
            return;
        };
        let Some(src) = event.source else { return };
        let now = battle.time();
        let me = &battle.actors()[i];
        let attacker = &battle.actors()[src];
        if !me.is_alive()
            || me.blocker().is_some()
            || me.buffs().iter().any(|b| b.key == COOLDOWN)
            // Silence is not checked: it does not stop the blink.
            || !me.can_cast_enemy_skill(now, false)
            || attacker.is_enemy()
            || !attacker.is_alive()
        {
            return;
        }
        let Some(to) = nearest_tile(battle, attacker.position(), me.route_destination()) else {
            return;
        };
        let actor = battle.actor_mut(i);
        let mut cd = Buff::new(COOLDOWN, Value::Null);
        cd.left = cooldown;
        actor.put(cd);
        // Ends an active palsy only; accumulated palsy stacks stay.
        actor.clear_palsying(now);
        // The action under way ends first.
        interrupt_casts(actor);
        reset_main_attack_at_cast_end(actor, "Blink", false);
        blink_state::blink(battle, i, to);
    }),
    ..Hooks::EMPTY
};
