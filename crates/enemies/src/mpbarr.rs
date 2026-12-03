// No JS kit (fid3 or upstream dev). 内测版自助出餐终端 / 自助出餐终端原型机 enemy_10077_mpbarr(_2), from the real game:
// - skill Spawn: cooldown 5, initCooldown 3, enemy_key enemy_10073_mpcar(_2);
// - prefab Skills/Spawn: EnemySkill (silence stops it: _ignoreSilence 0) with AlwaysTrigger and a
//   SummonEnemiesFollowMyRoute: 1 child at its own position (offset y -0.05), no delay, on its route, stops if the host
//   dies, the child gets enemy_mpbarr_summon (IgnoreAllButMoveCp: it skips the route's non-move checkpoints);
// - UnitMode _attack: EmptyActiveAbility with NeverTrigger (no attack while free); _combat: MeleeAttack (it hits its
//   blocker), the ordinary melee path.
// [ASSUMED]: the child is not counted in the wave totals (as every runtime summon here).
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
        // SummonEnemiesFollowMyRoute _stopSummonIfHostDead: nothing if the terminal died before the event.
        if !battle.actors()[source].is_alive() {
            return;
        }
        let (x, y) = battle.actors()[source].position();
        if let Some(child) = battle.spawn_child_at(source, x, y - 0.05, WaveChildSpawn::default()) {
            // enemy_mpbarr_summon (ON_BUFF_START IgnoreAllButMoveCp on BUFF_OWNER): the child's own rule for life.
            super::helpers::ignore_route_waits(battle, child);
        }
    });
}

/// Clip Skill of enemy_10077_mpbarr: length and OnAttack time.
const CAST: f64 = 2.5;
const SUMMON_AT: f64 = 0.9;

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    tick: Some(tick),
    ..Hooks::EMPTY
};
