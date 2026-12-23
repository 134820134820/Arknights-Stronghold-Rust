use super::*;
use simcore_model::math::hypot;

const CHARGE_RADIUS: f64 = 0.35; // Units this close to the charging boss are trampled.
const LINK_WIDTH: f64 = 0.5;
#[derive(Debug)]
pub(super) struct Params {
    raw_zero_aspd: bool,
    erosion: f64,
    ramp: f64,
    max_stacks: f64,
    charge: Option<ChargeSpec>,
    hidden: Option<Hidden>,
}

#[derive(Debug)]
struct ChargeSpec {
    cooldown: f64,
    initial: f64,
    duration: f64,
    speed: f64,
    scale: f64,
}

#[derive(Debug)]
struct Hidden {
    confession: f64,
    link: Option<(f64, f64)>,
    call: Option<SpringCall>,
}

#[derive(Debug)]
struct SpringCall {
    initial: f64,
    cooldown: f64,
    duration: f64,
    speed: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("1");
    Params {
        raw_zero_aspd: input.record["rawAspd"].as_f64() == Some(0.),
        erosion: input.talent_or("1.ep_damage_ratio", 0.),
        ramp: input.talent_or("2.attack_speed", 0.),
        max_stacks: input.talent_or("2.max_stack_cnt", 0.),
        charge: (!skill.is_null()).then(|| ChargeSpec {
            cooldown: num(skill, "cooldown", 0.),
            initial: num(skill, "initCooldown", 0.),
            duration: input.talent_or("3.duration", 0.),
            speed: input.talent_or("3.move_speed", 0.),
            scale: input.talent_or("3.atk_scale", 1.),
        }),
        hidden: input.key.ends_with("_2").then(|| {
            let call = input.skill("2");
            let link = input.skill("3");
            Hidden {
                confession: input.talent_or("4.damage_scale", 1.),
                link: (!link.is_null()).then(|| {
                    (
                        num(&link["bb"], "interval", 1.),
                        num(&link["bb"], "value", 0.),
                    )
                }),
                call: (!call.is_null()).then(|| SpringCall {
                    initial: num(call, "initCooldown", 0.),
                    cooldown: num(call, "cooldown", 0.),
                    duration: num(&call["bb"], "dog_duration", 0.),
                    speed: 1. + num(&call["bb"], "move_speed", 0.),
                }),
            }
        }),
    }
}

#[derive(Debug)]
struct Gun {
    last: Option<usize>,
    stacks: f64,
    left: f64,
    charge: Option<Charge>,
    confession_clock: f64,
    contacts: Vec<(usize, f64)>,
    call_left: f64,
}

#[derive(Debug)]
struct Charge {
    target: (f64, f64),
    until: f64,
    hit: Vec<usize>,
}

// Allies under the charge. This is an area selection, so airborne allies count too.
fn trampled(battle: &Battle, enemy: usize) -> Vec<usize> {
    let (x, y) = battle.actors()[enemy].position();
    battle
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(target, a)| {
            (a.overlaps_circle(x, y, CHARGE_RADIUS) && a.is_ally_aura_target()).then_some(target)
        })
        .collect()
}

pub(super) fn trample(battle: &mut Battle, enemy: usize, hit: &mut Vec<usize>, amount: f64) {
    for target in trampled(battle, enemy) {
        if !hit.contains(&target) {
            hit.push(target);
            unselected_hit(battle, enemy, target, amount, &[]);
        }
    }
}

fn unselected_hit(
    battle: &mut Battle,
    enemy: usize,
    target: usize,
    amount: f64,
    tags: &[&'static str],
) {
    let mut hit = DamageEvent::new(Some(enemy), DamageType::Phys, amount);
    hit.can_dodge = false;
    hit.is_skill = true;
    hit.ignore_select = true;
    hit.tags.push("enemyAbility");
    hit.tags.extend_from_slice(tags);
    battle.deal_damage(target, hit);
    // The gun inflicts erosion on all
    // damage it deals, including charges
    // and chains. A spring using the
    // same dash has no such talent.
    let erosion = battle.actors()[enemy]
        .enemy_ability()
        .and_then(|ability| ability.config::<Params>())
        .map_or(0., |p| p.erosion);
    if erosion > 0. {
        let amount = battle.actors()[enemy].attack() * erosion;
        super::helpers::elem(battle, enemy, target, amount, "erosion");
    }
}

// Advances the charge; the normal attack's cooldown runs independently of it.
fn tick_charge(battle: &mut Battle, enemy: usize, params: &Params) {
    let Some(spec) = &params.charge else { return };
    let now = battle.time();
    let actor = battle.actor_mut(enemy);
    let unbalanced = actor.displacement_active(now);
    let can_cast = can_cast_skill(actor, now, "1");
    let speed = (actor.movement_speed() + spec.speed) * 0.5 * DT; // Move speed 1 is 0.5 tiles per second.
    let Some(gun) = actor.content_mut().get_mut::<Gun>() else {
        return;
    };
    let mut charge = gun.charge.take();
    if let Some(mut running) = charge.take() {
        if unbalanced {
            charge = Some(running);
        } else {
            let from = actor.position();
            let arrived = actor.step_toward(running.target, speed);
            let (x, y) = actor.position();
            if !battle.ground_at(x, y) {
                battle.actor_mut(enemy).step_toward(from, f64::INFINITY);
            }
            let amount = battle.actors()[enemy].attack() * spec.scale;
            trample(battle, enemy, &mut running.hit, amount);
            let actor = battle.actor_mut(enemy);
            if arrived || now >= running.until || actor.position() == from {
                actor.remove("boss:charge");
                actor.clear_route();
            } else {
                charge = Some(running);
            }
        }
    }
    let actor = battle.actor_mut(enemy);
    let Some(gun) = actor.content_mut().get_mut::<Gun>() else {
        return;
    };
    gun.charge = charge;
    gun.left -= DT;
    if gun.left > 1e-9 || !can_cast || gun.charge.is_some() {
        return;
    }
    let ground = (0..battle.actors().len())
        .filter(|&target| battle.enemy_can_target(enemy, target, true) && battle.low_ground(target))
        .collect();
    let Some(target) = super::helpers::by_defense(battle, enemy, ground)
        .into_iter()
        .next()
    else {
        return;
    };
    let target = battle.actors()[target].position();
    let actor = battle.actor_mut(enemy);
    let Some(gun) = actor.content_mut().get_mut::<Gun>() else {
        return;
    };
    gun.charge = Some(Charge {
        target,
        until: now + spec.duration,
        hit: Vec::new(),
    });
    gun.left = spec.cooldown.max(DT);
    let mut buff = Buff::new("boss:charge", Value::Null);
    buff.left = spec.duration;
    buff.flags = json!({"noMove": true, "disarm": true});
    actor.put(buff);
}

pub(super) fn is_gun(actor: &Actor) -> bool {
    actor
        .enemy_ability()
        .and_then(|ability| ability.config::<Params>())
        .is_some()
}

fn confession(b: &mut Battle, unit: usize, scale: f64) {
    if b.actors().iter().enumerate().any(|(i, actor)| {
        i != unit && actor.alive && (is_gun(actor) || super::actrpa::is_spring(actor))
    }) {
        let mut buff = Buff::new(
            "boss:confession",
            json!({"physTakenMul":scale,"artsTakenMul":scale}),
        );
        buff.left = 0.35;
        b.actor_mut(unit).put(buff);
    } else {
        b.actor_mut(unit).remove("boss:confession");
    }
}

fn seg_dist((px, py): (f64, f64), (ax, ay): (f64, f64), (bx, by): (f64, f64)) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    let t = if length > 0. {
        (((px - ax) * dx + (py - ay) * dy) / length).clamp(0., 1.)
    } else {
        0.
    };
    hypot(px - (ax + t * dx), py - (ay + t * dy))
}

fn links(b: &mut Battle, gun: usize, interval: f64, amount: f64) {
    let from = b.actors()[gun].position();
    let mut targets = Vec::new();
    for spring in b
        .actors()
        .iter()
        .filter(|a| a.alive && super::actrpa::is_spring(a))
    {
        for (i, ally) in b.actors().iter().enumerate() {
            if ally.alive
                && !ally.is_hidden()
                && ally.is_operator()
                && seg_dist(ally.position(), from, spring.position()) <= LINK_WIDTH
                && !targets.contains(&i)
            {
                targets.push(i);
            }
        }
    }
    // The line's damage effect is attached on entry, removed on exit and
    // shared by overlapping rays. Only time in contact counts.
    let Some(state) = b.actor_mut(gun).content_mut().get_mut::<Gun>() else {
        return;
    };
    state.contacts.retain(|(i, _)| targets.contains(i));
    targets.retain(|&target| {
        let Some((_, elapsed)) = state.contacts.iter_mut().find(|(i, _)| *i == target) else {
            state.contacts.push((target, DT));
            return false;
        };
        *elapsed += DT;
        if *elapsed + 1e-9 < interval {
            return false;
        }
        *elapsed -= interval;
        true
    });
    for target in targets {
        unselected_hit(b, gun, target, amount, &["faithLink"]);
    }
}

fn tick_hidden(b: &mut Battle, unit: usize, hidden: &Hidden) {
    let now = b.time();
    let actor = b.actor_mut(unit);
    let can_cast = can_cast_skill(actor, now, "2");
    let Some(gun) = actor.content_mut().get_mut::<Gun>() else {
        return;
    };
    gun.confession_clock += DT;
    let refresh = gun.confession_clock >= 0.25 - 1e-9;
    if refresh {
        gun.confession_clock -= 0.25;
    }
    gun.call_left -= DT;
    let call = hidden
        .call
        .as_ref()
        .filter(|_| gun.call_left <= 1e-9 && can_cast);
    if refresh {
        confession(b, unit, hidden.confession);
    }
    if let Some((interval, amount)) = hidden.link {
        links(b, unit, interval.max(DT), amount);
    }
    if let Some(call) = call {
        let springs = b
            .actors()
            .iter()
            .enumerate()
            .filter_map(|(i, a)| (a.alive && super::actrpa::is_spring(a)).then_some(i))
            .collect::<Vec<_>>();
        if !springs.is_empty() {
            for spring in springs {
                super::actrpa::start_dash(b, spring, unit, call.duration, call.speed);
            }
            if let Some(gun) = b.actor_mut(unit).content_mut().get_mut::<Gun>() {
                gun.call_left = call.cooldown.max(DT);
            }
        }
    }
}

pub(super) fn aim(battle: &Battle, enemy: usize, targets: &mut Vec<usize>) {
    let range = battle.actors()[enemy]
        .enemy_definition()
        .map_or(0., |def| def.range_radius);
    let range = if range > 0. { range } else { 2. };
    let candidates = battle.enemy_skill_targets(enemy, range);
    if let Some(best) = super::helpers::by_defense(battle, enemy, candidates)
        .into_iter()
        .next()
    {
        targets.clear();
        targets.push(best);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    incoming: Some(|battle, enemy, ability, _| {
        if let Some(hidden) = ability.config::<Params>().and_then(|p| p.hidden.as_ref()) {
            confession(battle, enemy, hidden.confession);
        }
    }),
    // The boss cannot be blocked and starts at its attack speed floor.
    spawn: Some(|battle, enemy, ability| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(enemy);
        let mut buff = Buff::new("boss:unblockable", Value::Null);
        buff.persist = true;
        buff.flags = json!({"unblockable":true});
        actor.put(buff);
        super::helpers::aspd_floor(actor, params.raw_zero_aspd, 0.);
        actor.content_mut().insert(Gun {
            last: None,
            stacks: 0.,
            left: params
                .charge
                .as_ref()
                .map_or(f64::INFINITY, |skill| skill.initial),
            charge: None,
            confession_clock: 0.,
            contacts: Vec::new(),
            call_left: params
                .hidden
                .as_ref()
                .and_then(|h| h.call.as_ref())
                .map_or(f64::INFINITY, |call| call.initial),
        });
        battle.schedule_boss_mirror(enemy, "boss_battle_multi_player");
    }),
    // Replaces the attack's target only when the gun's own radius holds a target.
    prepare_strike: Some(|battle, enemy, _, targets, _| aim(battle, enemy, targets)),
    // The current strike already counts toward the new attack speed.
    after_attack: Some(|battle, enemy, ability, targets| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(enemy);
        let Some(gun) = actor.content_mut().get_mut::<Gun>() else {
            return;
        };
        let target = targets.first().map(|entry| entry.0);
        gun.stacks = if target == gun.last {
            gun.stacks + 1.
        } else {
            1.
        }
        .min(params.max_stacks);
        gun.last = target;
        let stacks = gun.stacks;
        super::helpers::aspd_floor(actor, params.raw_zero_aspd, params.ramp * stacks);
    }),
    // A landed attack builds the erosion gauge of its target.
    dealt: Some(|battle, enemy, target, ability, _, _| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        let amount = battle.actors()[enemy].attack() * params.erosion;
        super::helpers::elem(battle, enemy, target, amount, "erosion");
    }),
    tick_hidden: true,
    tick: Some(|battle, enemy, ability| {
        if let Some(params) = ability.config::<Params>() {
            tick_charge(battle, enemy, params);
            if let Some(hidden) = &params.hidden {
                tick_hidden(battle, enemy, hidden);
            }
        }
    }),
    ..Hooks::EMPTY
};
