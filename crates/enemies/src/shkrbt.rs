// No JS kit (fid3 or upstream dev). 聆风猎手 enemy_2135_shkrbt, from the real game:
// - skill Blink: cooldown 30, initCooldown 0, blackboard cooldown 30;
// - template enemy_shkrbt_blink_check (CommonAbilities/BlinkCheck, always on) ON_TAKE_DAMAGE: not blocked, no
//   enemy_shkrbt_cooldown buff -> nearest reachable tile to the damage source (MODIFIER_SOURCE; _checkOnSameTile, not
//   tile_end) -> TriggerEnemySkill Blink (interrupts the current action, clears palsy);
// - template enemy_shkrbt_blink: enemy_shkrbt_cooldown for `cooldown` s on itself, BlinkNode to that tile;
// - Blink's EnemySkill has _ignoreSilence 0 (silence stops it).
// [ASSUMED]: the source has to be a living unit of the other side; "reachable" = ground-passable for a walker, nearest
// to the attacker (its own tile first), ties by row then column; the route's end tile stands for tile_end; it re-paths
// from the new tile.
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
            || !me.can_cast_enemy_skill(now, true)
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
        actor.remove("palsy");
        // Blink EnemySkill _resetMainAbilityCdWhenCastEnd 1: the normal attack is ready after the blink.
        actor.reset_attack_cooldown();
        actor.set_position(to);
        actor.clear_route();
    }),
    ..Hooks::EMPTY
};
