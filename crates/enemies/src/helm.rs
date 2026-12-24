use super::*;
use simcore_engine::engine::hooks::Subscription;

const SHELL_CLIP: f64 = 70. / 30.; // Cast length of skill 1.
// The shell leaves 1.2333 s into the cast, not when the cast starts.
const SHELL_EVENT: f64 = 1.2333;

#[derive(Clone, Debug)]
pub(super) struct Params {
    shell: Option<(f64, f64)>,
    revive: Option<(f64, f64)>,
    drones: Option<(f64, f64, f64, f64, String, String)>,
    low_ratio: f64,
    low_scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let shell = input.skill("1");
    let drones = input.skill("2");
    let revive = input.skill("3");
    Params {
        revive: (!revive.is_null())
            .then(|| (num(revive, "initCooldown", 0.), num(revive, "cooldown", 0.))),
        shell: (!shell.is_null())
            .then(|| (num(shell, "initCooldown", 0.), num(shell, "cooldown", 0.))),
        drones: (!drones.is_null()).then(|| {
            (
                num(drones, "initCooldown", 0.),
                num(drones, "cooldown", 0.),
                num(&drones["bb"], "hp_ratio", 0.),
                num(&drones["bb"], "summon.hp_ratio", 1.),
                drones["bbStr"]["branch_id"]
                    .as_str()
                    .unwrap_or("boss_summon_enemy")
                    .into(),
                drones["bbStr"]["enemy_key"]
                    .as_str()
                    .unwrap_or("enemy_1005_yokai")
                    .into(),
            )
        }),
        low_ratio: input.talent_or("1.hp_ratio", 0.),
        low_scale: input.talent_or("1.damage_scale", 1.),
    }
}

#[derive(Debug)]
struct Helm {
    shell: f64,
    low: bool,
}
#[derive(Debug)]
struct Drone {
    boss: usize,
    ratio: f64,
    death: Subscription,
}
fn candidates(b: &mut Battle, i: usize) -> Vec<usize> {
    let a = &b.actors()[i];
    let (x, y) = a.position();
    let Some(definition) = a.enemy_definition() else {
        b.record_missing_field(i, "enemyDefinition.rangeRadius");
        return Vec::new();
    };
    let radius = if definition.range_radius > 0. {
        definition.range_radius
    } else {
        8.
    };
    b.actors()
        .iter()
        .enumerate()
        .filter(|&(j, ally)| b.enemy_can_target(i, j, true) && ally.overlaps_circle(x, y, radius))
        .map(|(j, _)| j)
        .collect()
}

fn drone_death(b: &mut Battle, victim: usize, reason: DeathReason, credit: Option<usize>, _: bool) {
    if b.hook_owner() != Some(victim) {
        return;
    }
    let Some(drone) = b.actors()[victim].content().get::<Drone>() else {
        return;
    };
    // Enemy exits do not always enqueue owner cleanup.
    drone.death.remove();
    if reason != DeathReason::Killed || drone.ratio <= 0. {
        return;
    }
    let credit = credit.filter(|&i| !b.actors()[i].is_enemy());
    let leader = &b.actors()[drone.boss];
    let boss = if leader.is_alive() {
        Some(drone.boss)
    } else {
        b.actors()
            .iter()
            .position(|a| a.is_alive() && a.is_boss() && a.key() == leader.key())
    };
    if let Some(boss) = boss {
        b.lose_hp(
            boss,
            b.actors()[boss].max_hp() * drone.ratio,
            credit,
            &["noHitLimit"],
        );
    }
}

// Skill 1 strikes. The cast is lost if the leader cannot finish it, and the
// skill fires nothing once its target is gone.
fn launch(b: &mut Battle, i: usize, target: usize, started: f64) {
    let now = b.time();
    if !super::helpers::attack_event_pending(&b.actors()[i], now, started)
        || !b.actors()[target].is_alive()
    {
        return;
    }
    let (y, x) = b.actors()[i].tile();
    let (row, col) = b.actors()[target].tile();
    let (px, py) = b.actors()[i].position();
    let mods = b.boss_summon_mods_for(i, 1.);
    let spawn = json!({"enemyKey":"enemy_9016_acstmr","tag":"part","countInTotal":false,"mods":mods,
        "route":{"start":[y,x],"end":[row,col],"checkpoints":[{"type":"WAIT","time":99999}]}});
    if let Some(shell) = b.spawn_boss_enemy(spawn, Some((px, py))) {
        b.actor_mut(shell)
            .content_mut()
            .insert(super::helm_shell::Target { row, col, boss: i });
    }
}

// (start the cut, end the cut) at one check of the low-HP damage cut.
fn guard_turn(low: bool, hp: f64, ratio: f64) -> (bool, bool) {
    (!low && hp < ratio, low && hp >= ratio)
}

fn cast_shell(b: &mut Battle, i: usize, p: &Params) -> Option<f64> {
    let (_, cooldown) = p.shell?;
    let a = &b.actors()[i];
    let Some(state) = a.content().get::<Helm>() else {
        b.record_missing_field(i, "content.helm");
        return None;
    };
    if state.shell > 1e-9 || !can_cast_skill(a, b.time(), "1") {
        return None;
    }
    let mut targets = candidates(b, i);
    targets.retain(|&j| b.actors()[j].is_operator());
    b.sort_enemy_attack_targets(i, &mut targets);
    targets.sort_by(|&j, &k| b.actors()[k].attack().total_cmp(&b.actors()[j].attack()));
    let target = *targets.first()?;
    let Some(state) = b.actor_mut(i).content_mut().get_mut::<Helm>() else {
        b.record_missing_field(i, "content.helm");
        return None;
    };
    state.shell = (cooldown + SHELL_CLIP).max(DT);
    let started = b.time();
    b.after_effect(SHELL_EVENT, false, move |b| launch(b, i, target, started));
    Some(SHELL_CLIP)
}

// Summons the drones at the clip's event; the cooldown starts only after the cast has recovered.
fn cast_drones(b: &mut Battle, i: usize, p: &Params) -> Option<f64> {
    let (initial, cooldown, ratio, hp_ratio, branch, key) = p.drones.as_ref()?;
    let a = &b.actors()[i];
    if !skill_timer_out(a, "2", *initial) || !can_cast_skill(a, b.time(), "2") {
        return None;
    }
    let cast = Cast::Clip(115. * DT);
    let duration = cast.seconds(a);
    let event = cast.at(a, 64. * DT);
    let (ratio, hp_ratio, branch, key) = (*ratio, *hp_ratio, branch.clone(), key.clone());
    begin_skill(b.actor_mut(i), "2", *cooldown, duration);
    on_skill_event(b, i, "2", event, move |b| {
        summon_drones(b, i, ratio, hp_ratio, &branch, &key);
    });
    Some(duration)
}

fn summon_drones(b: &mut Battle, i: usize, ratio: f64, hp_ratio: f64, branch: &str, key: &str) {
    let mods = b.boss_summon_mods_for(i, if hp_ratio > 0. { hp_ratio } else { 1. });
    let drones = b.spawn_boss_branch(branch, 0, &mods).unwrap_or_else(|| {
        let (x, y) = b.actors()[i].position();
        let pos = b.actors()[i].tile();
        let goal = b.nearest_boss_goal(pos).unwrap_or(pos);
        b.spawn_boss_enemy(
            json!({"enemyKey":key,"mods":mods,"route":{"start":pos,"end":goal}}),
            Some((x, y)),
        )
        .into_iter()
        .collect()
    });
    for drone in drones {
        let death = b
            .hooks_mut()
            .on_death_context
            .on_owned(drone, 50, false, drone_death);
        b.actor_mut(drone).content_mut().insert(Drone {
            boss: i,
            ratio,
            death,
        });
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.helm.params");
            return;
        };
        let actor = b.actor_mut(i);
        actor.set_enemy_attack_form(DamageType::Arts, false);
        super::helpers::bound_leader(actor);
        actor.content_mut().insert(Helm {
            shell: p.shell.map_or(f64::INFINITY, |(init, _)| init),
            low: false,
        });
    }),
    tick: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.helm.params");
            return;
        };
        let now = b.time();
        let a = b.actor_mut(i);
        let hp = a.effective_hp_ratio();
        super::helpers::observe_attack_state(a, now);
        if let Some((init, ..)) = &p.drones {
            tick_skill(a, "2", *init);
        }
        if let Some((init, _)) = p.revive {
            tick_skill(a, "3", init);
        }
        let Some(state) = a.content_mut().get_mut::<Helm>() else {
            b.record_missing_field(i, "content.helm");
            return;
        };
        // HP is checked on every tick.
        let (guard, unguard) = guard_turn(state.low, hp, p.low_ratio);
        if guard {
            state.low = true;
        }
        // The damage reduction lasts only below the HP threshold.
        // Returning to or above it ends the reduction.
        if unguard {
            state.low = false;
        }
        state.shell -= DT;
        if guard {
            let mut buff = Buff::new(
                "boss:helmGuard",
                json!({"physTakenMul":p.low_scale,"artsTakenMul":p.low_scale}),
            );
            buff.persist = true;
            a.put(buff);
        }
        if unguard {
            a.remove("boss:helmGuard");
        }
    }),
    lock_targets: Some(|b, i, _, targets| {
        let choices = candidates(b, i);
        if !choices.is_empty() {
            let j = choices[(b.rng_draw() * choices.len() as f64) as usize];
            targets.clear();
            targets.push(j);
        }
    }),
    attack_turn: Some(|b, i, ability, own| {
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.helm.params");
            return None;
        };
        // Skill 1 comes before skill 2, and both need a target. Only the hidden
        // leader has skill 3, which needs none.
        if !own && let Some(duration) = cast_shell(b, i, p).or_else(|| cast_drones(b, i, p)) {
            return Some(duration);
        }
        let (init, cooldown) = p.revive?;
        let a = &b.actors()[i];
        if !skill_timer_out(a, "3", init) || !can_cast_skill(a, b.time(), "3") {
            return None;
        }
        // The revive animation only takes time: no damage or heal.
        let duration = Cast::Clip(133. * DT).seconds(a);
        begin_skill(b.actor_mut(i), "3", cooldown, duration);
        Some(duration)
    }),
    ..Hooks::EMPTY
};

#[cfg(test)]
mod tests {
    #[test]
    fn helm_guard_ends_back_above_the_threshold() {
        // hp_ratio 0.2: below starts the cut, at or above ends it, otherwise nothing changes.
        assert_eq!(super::guard_turn(false, 0.19, 0.2), (true, false));
        assert_eq!(super::guard_turn(true, 0.19, 0.2), (false, false));
        assert_eq!(super::guard_turn(true, 0.2, 0.2), (false, true));
        assert_eq!(super::guard_turn(false, 0.5, 0.2), (false, false));
    }
}
