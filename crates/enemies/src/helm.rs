use super::*;
use simcore_engine::engine::hooks::Subscription;

const SHELL_CLIP: f64 = 2.333;
// Skill 1 waits for its attack event: the shell projectile leaves at the event time rather than cast start.
const SHELL_EVENT: f64 = 1.2333;

#[derive(Debug)]
pub(super) struct Params {
    shell: Option<(f64, f64)>,
    drones: Option<(f64, f64, f64, f64, String, String)>,
    low_ratio: f64,
    low_scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let shell = input.skill("1");
    let drones = input.skill("2");
    Params {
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
    drones: f64,
    low: bool,
    poll: f64,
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
        .filter(|&(j, ally)| b.enemy_can_target(i, j, true) && ally.body_near(x, y, radius))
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

// The attack event of skill 1. The cast is lost if the leader cannot finish it, and the
// skill emits nothing once its target is gone.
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

// (start the cut, end the cut) at one poll of acstmk_t_1.
fn guard_turn(low: bool, hp: f64, ratio: f64) -> (bool, bool) {
    (!low && hp < ratio, low && hp >= ratio)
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
            drones: p.drones.as_ref().map_or(f64::INFINITY, |d| d.0),
            low: false,
            poll: 0.,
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
        let cast = super::helpers::observe_attack_state(a, now);
        let Some(state) = a.content_mut().get_mut::<Helm>() else {
            b.record_missing_field(i, "content.helm");
            return;
        };
        state.poll += DT;
        let poll = state.poll >= 0.25 - 1e-9;
        if poll {
            state.poll -= 0.25;
        }
        let (guard, unguard) = if poll {
            guard_turn(state.low, hp, p.low_ratio)
        } else {
            (false, false)
        };
        if guard {
            state.low = true;
        }
        // The damage reduction lasts only below the HP threshold.
        // Returning to or above it ends the reduction.
        if unguard {
            state.low = false;
        }
        state.shell -= DT;
        state.drones -= DT;
        let drones = p.drones.as_ref().filter(|_| cast && state.drones <= 1e-9);
        if let Some((_, cooldown, ..)) = drones {
            state.drones = cooldown.max(DT);
        }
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
        if let Some((_, _, ratio, hp_ratio, branch, key)) = drones {
            let mods = b.boss_summon_mods_for(i, if *hp_ratio > 0. { *hp_ratio } else { 1. });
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
                // kitHelm attaches the link after the drone's native abilities.
                let death = b
                    .hooks_mut()
                    .on_death_context
                    .on_owned(drone, 50, false, drone_death);
                b.actor_mut(drone).content_mut().insert(Drone {
                    boss: i,
                    ratio: *ratio,
                    death,
                });
            }
        }
    }),
    prepare_strike: Some(|b, i, _, targets, _| {
        let choices = candidates(b, i);
        if !choices.is_empty() {
            let j = choices[(b.rng_draw() * choices.len() as f64) as usize];
            targets.clear();
            targets.push(j);
        }
    }),
    attack_turn: Some(|b, i, ability, own| {
        if own {
            return None;
        }
        let Some(p) = ability.config::<Params>() else {
            b.record_missing_field(i, "ability.helm.params");
            return None;
        };
        let (_, cooldown) = p.shell?;
        let a = &b.actors()[i];
        let Some(state) = a.content().get::<Helm>() else {
            b.record_missing_field(i, "content.helm");
            return None;
        };
        if state.shell > 1e-9 || !a.can_cast_enemy_skill(b.time(), true) {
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
    }),
    ..Hooks::EMPTY
};

#[cfg(test)]
mod tests {
    #[test]
    fn issue_05_l_05_helm_guard_ends_back_above_the_threshold() {
        // hp_ratio 0.2: below starts the cut, at or above ends it, otherwise nothing changes.
        assert_eq!(super::guard_turn(false, 0.19, 0.2), (true, false));
        assert_eq!(super::guard_turn(true, 0.19, 0.2), (false, false));
        assert_eq!(super::guard_turn(true, 0.2, 0.2), (false, true));
        assert_eq!(super::guard_turn(false, 0.5, 0.2), (false, false));
    }
}
