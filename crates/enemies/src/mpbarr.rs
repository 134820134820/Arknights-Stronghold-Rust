// The food terminal starts with a 3 s cooldown and normally
// summons every 5 s of cooldown. Silence prevents the cast.
// A successful cast spawns one cart on the terminal's
// route at its position, offset by -0.05 on the
// vertical axis. The cart appears without an added
// delay and skips route waits. The terminal attacks
// its blocker in melee but cannot attack while free.
// The simulation excludes summoned carts from wave totals.
use super::*;

#[derive(Debug)]
pub(super) struct Params {
    cooldown: f64,
    initial: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("Spawn");
    Params {
        cooldown: num(skill, "cooldown", 5.),
        initial: num(skill, "initCooldown", 3.),
    }
}

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let now = battle.time();
    let actor = battle.actor_mut(source);
    if !tick_cooldown(actor, p.initial) || !actor.can_cast_enemy_skill(now, true) {
        return;
    }
    actor
        .content_mut()
        .insert(SkillCooldown((p.cooldown + CAST).max(DT)));
    battle.after_effect(SUMMON_AT, false, move |battle| {
        // A terminal that dies before the summon produces no cart.
        if !battle.actors()[source].is_alive() {
            return;
        }
        let (x, y) = battle.actors()[source].position();
        if let Some(child) = battle.spawn_child_at(source, x, y - 0.05, WaveChildSpawn::default()) {
            // A cart skips route waits throughout its lifetime.
            super::helpers::ignore_route_waits(battle, child);
        }
    });
}

/// Duration of the cast and time at which the cart appears.
const CAST: f64 = 2.5;
const SUMMON_AT: f64 = 0.9;

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    tick: Some(tick),
    ..Hooks::EMPTY
};
