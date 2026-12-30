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

/// Choose the nearest tile around the attacker with a route to the exit. Staying on the same tile costs no blink.
fn landing_tile(battle: &Battle, hunter: usize, attacker: usize) -> Option<(f64, f64)> {
    let me = &battle.actors()[hunter];
    let (exit, (x, y)) = (me.route_destination(), me.position());
    let grid = battle.battlefield();
    let (r0, c0) = battle.actors()[attacker].tile();
    let mut best = None;
    let mut least = f64::INFINITY;
    for tile in (r0 - 1..=r0 + 1).flat_map(|r| (c0 - 1..=c0 + 1).map(move |c| (r, c))) {
        if Some(tile) == exit
            || !grid.inside(tile)
            || !grid.ground_passable(tile)
            || exit.is_some_and(|exit| !grid.ground_reachable(tile, exit))
        {
            continue;
        }
        let (dx, dy) = (f64::from(tile.1) - x, f64::from(tile.0) - y);
        let d = dx * dx + dy * dy;
        if d < least {
            (best, least) = (Some(tile), d);
        }
    }
    best.filter(|&tile| tile != me.tile()).map(|(r, c)| (f64::from(c), f64::from(r)))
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
        let Some(to) = landing_tile(battle, i, src) else {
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
        blink_state::blink(battle, i, move |b| {
            let actor = b.actor_mut(i);
            actor.set_position(to);
            actor.clear_route();
        });
    }),
    ..Hooks::EMPTY
};
