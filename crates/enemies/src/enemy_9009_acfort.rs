use super::helpers::missile;
use super::*;
use simcore_engine::engine::EnemyShotTarget;

/// Seconds from the start of the KillOthers cast to the grab.
const GRAB_AT: f64 = 19. / 30.;

#[derive(Clone, Debug)]
pub(super) struct Params {
    grab: Value,
    fire: Value,
    max_ammo: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        grab: input.skill("KillOthers").clone(),
        fire: input.skill("FireWeapon").clone(),
        max_ammo: num(&input.record["sp"], "maxSp", 3.).max(1.),
    }
}

#[derive(Debug)]
struct Cloud {
    ammo: f64,
    /// The targets this cloud has grabbed, whose buff has yet to finish.
    grabbed: Vec<usize>,
}

fn targets(battle: &Battle, i: usize) -> Vec<usize> {
    (0..battle.actors().len())
        .filter(|&j| battle.enemy_can_target(i, j, true))
        .collect()
}

fn bb(skill: &Value, key: &str) -> f64 {
    skill["bb"][key].as_f64().unwrap_or_else(|| panic!("acfort KillOthers has no value {key}"))
}

/// The grab on `prey` has finished: the cloud gains `gain` SP, up to `cap`.
fn give_sp(battle: &mut Battle, i: usize, prey: usize, gain: f64, cap: f64) {
    let cloud = battle.actor_mut(i).content_mut().get_mut::<Cloud>().unwrap();
    if let Some(k) = cloud.grabbed.iter().position(|&j| j == prey) {
        cloud.grabbed.swap_remove(k);
        cloud.ammo = (cloud.ammo + gain).min(cap);
    }
}

/// KillOthers takes up to three other flying enemies, nearest first, skipping bosses and those already grabbed.
/// Its radius is `range_radius` x 2.5.
fn prey(battle: &Battle, i: usize, grab: &Value) -> Vec<usize> {
    let (x, y) = battle.actors()[i].position();
    let radius = skill_select_radius(grab, &battle.actors()[i], 2.5, true);
    let mut prey: Vec<_> = battle
        .actors()
        .iter()
        .enumerate()
        .filter(|&(j, target)| {
            i != j
                && target.is_alive()
                && !target.is_hidden()
                && target.is_flying()
                && target.enemy_definition().is_some_and(|def| def.rank == "NORMAL")
                && target.spawn_tag() != Some("boss")
                && target.overlaps_circle(x, y, radius)
                && !target.buffs().iter().any(|buff| buff.key == "ab:devoured")
        })
        .map(|(j, _)| j)
        .collect();
    prey.sort_by(|&p, &q| helpers::by_hatred(battle, p, q));
    prey.truncate(3);
    prey
}

/// Fire one shot plus one per remaining SP. Each shot picks a new random target and clears SP.
fn fire(battle: &mut Battle, i: usize, p: &Params) -> Option<f64> {
    const CAST: Cast = Cast::AttackSpeed { clip: 2., max_scale: Some(1.) };
    const RELEASE: f64 = 28. / 30.;
    const DELTA: f64 = 0.3;
    const SPEED: f64 = 10.;
    let actor = &battle.actors()[i];
    let cost = num(&p.fire, "spCost", 1.).max(1.);
    if p.fire.is_null()
        || actor.content().get::<Cloud>().unwrap().ammo < cost
        || !can_cast_skill(actor, battle.time(), "FireWeapon")
        || skill_timer(actor, "FireWeapon").is_none_or(|left| left > 1e-9)
        || targets(battle, i).is_empty()
    {
        return None;
    }
    let actor = battle.actor_mut(i);
    let ammo = &mut actor.content_mut().get_mut::<Cloud>().unwrap().ammo;
    *ammo -= cost;
    let shots = 1 + *ammo as usize;
    let (seconds, release, scale) = (CAST.seconds(actor), CAST.at(actor, RELEASE), CAST.scale(actor));
    begin_skill(actor, "FireWeapon", num(&p.fire, "cooldown", 0.), seconds);
    let atk_scale = num(&p.fire["bb"], "atk_scale", 1.);
    for shot in 0..shots {
        on_skill_event(battle, i, "FireWeapon", release + shot as f64 * DELTA * scale, move |b| {
            let choices = targets(b, i);
            if choices.is_empty() {
                return;
            }
            let target = choices[(b.rng_draw() * choices.len() as f64) as usize];
            b.actor_mut(i).content_mut().get_mut::<Cloud>().unwrap().ammo = 0.;
            let shot = b.payload(i);
            b.enemy_projectile(i, EnemyShotTarget::Homing(target), SPEED, false, move |b, hit, _, _| {
                if let Some(target) = hit.filter(|&j| b.actors()[j].is_alive()) {
                    missile(b, shot, target, atk_scale, DamageType::Phys);
                }
            });
        });
    }
    Some(seconds)
}

fn kill_others(battle: &mut Battle, i: usize, p: &Params) -> Option<f64> {
    let actor = &battle.actors()[i];
    if p.grab.is_null()
        || !can_cast_skill(actor, battle.time(), "KillOthers")
        || skill_timer(actor, "KillOthers").is_none_or(|left| left > 1e-9)
    {
        return None;
    }
    let prey = prey(battle, i, &p.grab);
    if prey.is_empty() {
        return None;
    }
    let duration = bb(&p.grab, "duration");
    let gain = bb(&p.grab, "sp");
    let cap = p.max_ammo;
    let cast = Cast::Specified(duration).seconds(&battle.actors()[i]);
    begin_skill(battle.actor_mut(i), "KillOthers", num(&p.grab, "cooldown", 0.), cast);
    on_skill_event(battle, i, "KillOthers", event_delay(battle.frame(), GRAB_AT, 1.), move |battle| {
        for j in prey {
            if !battle.actors()[j].is_alive() {
                continue;
            }
            let mut buff = Buff::new("ab:devoured", Value::Null);
            buff.left = duration;
            buff.flags = json!({"noMove": true});
            battle.actor_mut(j).put(buff);
            battle.actor_mut(i).content_mut().get_mut::<Cloud>().unwrap().grabbed.push(j);
            battle.after_effect(duration, false, move |battle| {
                if battle.actors()[j].is_alive() {
                    battle.kill_wave_actor(j, None);
                }
                give_sp(battle, i, j, gain, cap);
            });
        }
    });
    Some(duration)
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let actor = battle.actor_mut(i);
        actor.content_mut().insert(Cloud {
            ammo: 0.,
            grabbed: Vec::new(),
        });
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let p = ability.config::<Params>().unwrap();
        let actor = battle.actor_mut(i);
        if !p.fire.is_null() {
            tick_skill(actor, "FireWeapon", num(&p.fire, "initCooldown", 0.));
        }
        if !p.grab.is_null() {
            tick_skill(actor, "KillOthers", num(&p.grab, "initCooldown", 0.));
        }
        // A grabbed target that died before its buff ran out: the buff finished with it.
        let gone: Vec<usize> = battle.actors()[i]
            .content()
            .get::<Cloud>()
            .unwrap()
            .grabbed
            .iter()
            .copied()
            .filter(|&j| !battle.actors()[j].is_alive())
            .collect();
        if !gone.is_empty() {
            let gain = bb(&p.grab, "sp");
            for j in gone {
                give_sp(battle, i, j, gain, p.max_ammo);
            }
        }
    }),
    attack_turn: Some(|battle, i, ability, _| {
        // Both skills look for their own targets, so they need no target of the attack.
        let p = ability.config::<Params>().unwrap();
        fire(battle, i, p).or_else(|| kill_others(battle, i, p))
    }),
    ..Hooks::EMPTY
};
