use super::*;
use simcore_engine::engine::EnemyShotTarget;
use simcore_model::math::hypot;

pub const REFRACTION_BUFF: &str = "ab:refraction";

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    res: f64,
    arts_slow: Option<(f64, f64)>,
    death_shot: Option<DeathShot>,
}

#[derive(Clone, Copy, Debug)]
struct DeathShot {
    radius: f64,
    bonus: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        res: input
            .talent("refracting.magic_resistance")
            .or_else(|| input.talent("Refracting.magic_resistance"))
            .unwrap_or(finite_or(&input.record["defaultRes"], 0.)),
        death_shot: (input.record["deathShot"] == true).then(|| DeathShot {
            radius: input.talent_or("refracting.range_radius", 1.2),
            bonus: input.talent_or("refracting.acrefd[magic-resistance].magic_resistance", 10.),
        }),
        arts_slow: (input.record["artsSlow"] == true).then(|| {
            (
                input.talent_or("refracting.attack_speed", -50.),
                input.talent_or("refracting.duration", 3.),
            )
        }),
    }
}

/// Apply at the tick hook, after projectiles and redeployment. Stop/start only when silence changes.
pub fn refraction_changed(previous: &mut Option<bool>, silenced: bool) -> Option<bool> {
    let enabled = Some(!silenced);
    if *previous == enabled {
        None
    } else {
        *previous = enabled;
        enabled
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, actor, ability| tick(battle.actor_mut(actor), ability)),
    taken: Some(arts_slow),
    death: Some(death_shot),
    ..Hooks::EMPTY
};

#[derive(Debug, Default)]
struct RefractionState(Option<bool>);

fn tick(actor: &mut Actor, ability: &EnemyAbility) {
    if let Some(c) = ability.config::<Params>() {
        update(actor, c.res, false);
    }
}

pub(super) fn update(actor: &mut Actor, res: f64, retain_on_rebirth: bool) {
    let silent = actor.flag(Flag::Silence);
    let previous = &mut actor.content_mut().get_or_default::<RefractionState>().0;
    if let Some(on) = refraction_changed(previous, silent) {
        if on {
            let mut buff = Buff::new(REFRACTION_BUFF, json!({"resFlat":res}));
            buff.persist = retain_on_rebirth;
            actor.put(buff);
        } else {
            actor.remove(REFRACTION_BUFF);
        }
    }
}

// Taking arts damage slows the attack speed for a while.
fn arts_slow(
    battle: &mut Battle,
    target: usize,
    ability: &EnemyAbility,
    hit: &DamageEvent,
    _: f64,
) {
    let Some((aspd, duration)) = ability.config::<Params>().and_then(|p| p.arts_slow) else {
        return;
    };
    if duration <= 0. || hit.kind != DamageType::Arts || battle.actors()[target].flag(Flag::Silence)
    {
        return;
    }
    let Some(attacker) = hit.source.filter(|&i| battle.actors()[i].is_alive()) else {
        return;
    };
    let mut buff = Buff::new("reg:refslow", json!({"aspd": aspd}));
    buff.left = duration;
    battle.actor_mut(attacker).put(buff);
}

// On death, unless silenced, the enemy fires one last shot.
fn death_shot(battle: &mut Battle, enemy: usize, ability: &EnemyAbility, _: Option<usize>) {
    let Some(shot) = ability.config::<Params>().and_then(|p| p.death_shot) else {
        return;
    };
    let source = &battle.actors()[enemy];
    if shot.bonus <= 0. || source.flag(Flag::Silence) {
        return;
    }
    let (x, y) = source.position();
    let mut best = None;
    for (i, actor) in battle.actors().iter().enumerate() {
        if !actor.is_enemy()
            || !actor.is_alive()
            || actor.is_hidden()
            || !actor.overlaps_circle(x, y, shot.radius)
        {
            continue;
        }
        let (tx, ty) = actor.position();
        let distance = hypot(tx - x, ty - y);
        let resistance = actor.defenses().1;
        if best.is_none_or(|(_, res, dist)| {
            resistance < res || (resistance == res && distance < dist - 1e-9)
        }) {
            best = Some((i, resistance, distance));
        }
    }
    let Some((target, _, _)) = best else {
        return;
    };
    // The dead enemy still counts as the shot's source.
    battle.enemy_projectile(
        enemy,
        EnemyShotTarget::Homing(target),
        4., // Projectile speed.
        false,
        move |battle, target, _, _| {
            let Some(target) = target else { return };
            let actor = battle.actor_mut(target);
            let existing = actor.buffs().iter().find(|buff| buff.key == "reg:res");
            let mut buff = existing.cloned().unwrap_or_else(|| {
                let mut buff = Buff::new("reg:res", json!({"resFlat": shot.bonus}));
                buff.stacks = 0;
                buff
            });
            buff.stacks = (buff.stacks + 1).min(9999);
            actor.put(buff);
        },
    );
}
