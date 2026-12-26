use super::*;
use simcore_model::{grid::Tile, math::hypot};

const CHARGE_RADIUS: f64 = 0.35; // Units this close to the charging boss are trampled.
const LINK_WIDTH: f64 = 0.5;
// The charge looks this often whether it has come this near its target tile, and may run this far off the tile centres.
const TRACE_LOOK: f64 = 0.3;
const TRACE_REACHED: f64 = 0.4;
const TRACE_OFFSET: f64 = 0.4;
#[derive(Clone, Debug)]
pub(super) struct Params {
    raw_zero_aspd: bool,
    erosion: f64,
    ramp: f64,
    max_stacks: f64,
    charge: Option<ChargeSpec>,
    hidden: Option<Hidden>,
}

#[derive(Clone, Debug)]
struct ChargeSpec {
    cooldown: f64,
    initial: f64,
    duration: f64,
    speed: f64,
    scale: f64,
}

#[derive(Clone, Debug)]
struct Hidden {
    confession: f64,
    link: Option<(f64, f64)>,
    call: Option<SpringCall>,
}

#[derive(Clone, Debug)]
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
                    speed: num(&call["bb"], "move_speed", 0.),
                }),
            }
        }),
    }
}

#[derive(Debug)]
struct Gun {
    last: Option<usize>,
    stacks: f64,
    charge: Option<Charge>,
    /// The charge found nobody to run at and is over.
    rearm: bool,
    contacts: Vec<(usize, f64)>,
}

#[derive(Debug)]
struct Charge {
    target: usize,
    /// The tile it walks to, None once it follows its own route again.
    goal: Option<Tile>,
    look_at: f64,
    until: f64,
    touching: Vec<usize>,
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

/// The charge strikes whoever enters its circle: once per contact, and again after leaving it. `touching` holds the units
/// struck in the contact they are still in.
pub(super) fn trample(battle: &mut Battle, enemy: usize, touching: &mut Vec<usize>, amount: f64) {
    let (x, y) = battle.actors()[enemy].position();
    touching.retain(|&target| {
        let actor = &battle.actors()[target];
        actor.is_alive() && actor.overlaps_circle(x, y, CHARGE_RADIUS)
    });
    for target in trampled(battle, enemy) {
        if !touching.contains(&target) {
            touching.push(target);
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

// The charge: for its duration the leader is faster, cannot be blocked and does not attack, and it walks round the pits
// to the tile of the highest-DEF operator on low ground. Every `TRACE_LOOK` it checks whether it is within
// `TRACE_REACHED` of that tile; once it is, the charge ends and both basic attacks are ready. If the target falls first,
// it rushes on along its own route until the time is up.
fn tick_charge(battle: &mut Battle, enemy: usize, params: &Params) {
    let Some(spec) = &params.charge else { return };
    let now = battle.time();
    let actor = battle.actor_mut(enemy);
    let (x, y) = actor.position();
    let Some(gun) = actor.content_mut().get_mut::<Gun>() else {
        return;
    };
    if std::mem::take(&mut gun.rearm) {
        actor.reattach_attacks();
        return;
    }
    if let Some(mut running) = gun.charge.take() {
        let amount = battle.actors()[enemy].attack() * spec.scale;
        trample(battle, enemy, &mut running.touching, amount);
        let mut reached = false;
        if now >= running.look_at - 1e-9 {
            running.look_at += TRACE_LOOK;
            if !battle.actors()[running.target].is_alive() {
                running.goal = None;
                battle.stop_trace(enemy);
            }
            reached = running
                .goal
                .is_some_and(|(row, col)| hypot(f64::from(col) - x, f64::from(row) - y) <= TRACE_REACHED);
        }
        if reached || now >= running.until - 1e-9 {
            battle.stop_trace(enemy);
            let actor = battle.actor_mut(enemy);
            actor.remove("boss:charge");
            actor.clear_route();
            actor.reattach_attacks();
        } else if let Some(gun) = battle.actor_mut(enemy).content_mut().get_mut::<Gun>() {
            gun.charge = Some(running);
        }
    }
}

/// The charge, picked in the place of an attack, begins at once. With nobody on low
/// ground to charge at it is over again, and the skill is spent.
fn cast_charge(battle: &mut Battle, enemy: usize, spec: &ChargeSpec) -> Option<f64> {
    let now = battle.time();
    let actor = &battle.actors()[enemy];
    let charging = actor.content().get::<Gun>().is_none_or(|gun| gun.charge.is_some());
    if charging || !skill_timer_out(actor, "1", spec.initial) || !can_cast_skill(actor, now, "1") {
        return None;
    }
    if !(0..battle.actors().len()).any(|j| battle.enemy_can_target(enemy, j, true)) {
        return None;
    }
    begin_skill(battle.actor_mut(enemy), "1", spec.cooldown, 0.);
    let ground = (0..battle.actors().len())
        .filter(|&target| battle.enemy_can_target(enemy, target, true) && battle.low_ground(target))
        .collect();
    let Some(target) = super::helpers::by_defense(battle, enemy, ground)
        .into_iter()
        .next()
    else {
        battle.actor_mut(enemy).content_mut().get_mut::<Gun>()?.rearm = true;
        return Some(0.);
    };
    let tile = battle.actors()[target].tile();
    let offset = (
        (2. * battle.rng_draw() - 1.) * TRACE_OFFSET,
        (2. * battle.rng_draw() - 1.) * TRACE_OFFSET,
    );
    let goal = battle.trace_ground_tile(enemy, tile, offset);
    let actor = battle.actor_mut(enemy);
    let gun = actor.content_mut().get_mut::<Gun>()?;
    gun.charge = Some(Charge {
        target,
        goal,
        look_at: now + TRACE_LOOK,
        until: now + spec.duration,
        touching: Vec::new(),
    });
    let mut buff = Buff::new("boss:charge", json!({"moveFlat": spec.speed}));
    buff.left = spec.duration;
    buff.flags = json!({"disarm": true, "unblockable": true});
    actor.put(buff);
    Some(0.)
}

/// The call, picked in the place of an attack once a spring stands: the springs come running, and the leader stands
/// channelling all the while.
fn cast_call(b: &mut Battle, unit: usize, call: &SpringCall) -> Option<f64> {
    let actor = &b.actors()[unit];
    if !skill_timer_out(actor, "2", call.initial) || !can_cast_skill(actor, b.time(), "2") {
        return None;
    }
    let springs: Vec<_> = (0..b.actors().len())
        .filter(|&i| b.actors()[i].alive && super::actrpa::is_spring(&b.actors()[i]))
        .collect();
    if springs.is_empty() {
        return None;
    }
    begin_skill(b.actor_mut(unit), "2", call.cooldown, call.duration);
    for spring in springs {
        super::actrpa::start_dash(b, spring, unit, call.duration, call.speed);
    }
    Some(call.duration)
}

pub(super) fn is_gun(actor: &Actor) -> bool {
    actor
        .enemy_ability()
        .and_then(|ability| ability.config::<Params>())
        .is_some()
}

fn confession(b: &mut Battle, unit: usize, scale: f64) {
    let shielded = b.actors()[unit].alive
        && b.actors().iter().enumerate().any(|(i, actor)| {
            i != unit && actor.alive && (is_gun(actor) || super::actrpa::is_spring(actor))
        });
    let mods = shielded.then(|| json!({"physTakenMul":scale,"artsTakenMul":scale}));
    b.hold_own(unit, "boss:confession", mods);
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
    let dt = b.dt();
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
            state.contacts.push((target, dt));
            return false;
        };
        *elapsed += dt;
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

/// Blocked, it attacks the unit blocking it first; otherwise the highest DEF.
pub(super) fn aim(battle: &Battle, enemy: usize, targets: &mut Vec<usize>) {
    if battle.actors()[enemy].blocker().is_some() {
        return;
    }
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
    // The boss starts at its attack speed floor. Only its charge cannot be blocked.
    spawn: Some(|battle, enemy, ability| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        if let Some(scale) = params.hidden.as_ref().map(|h| h.confession) {
            battle.hold_aura_on(enemy, Watch::ANYONE, move |b| confession(b, enemy, scale));
        }
        let actor = battle.actor_mut(enemy);
        super::helpers::aspd_floor(actor, params.raw_zero_aspd, 0.);
        actor.content_mut().insert(Gun {
            last: None,
            stacks: 0.,
            charge: None,
            rearm: false,
            contacts: Vec::new(),
        });
        battle.schedule_boss_mirror(enemy, "boss_battle_multi_player");
    }),
    // Replaces the attack's target only when the gun's own radius holds a target.
    lock_targets: Some(|battle, enemy, _, targets| aim(battle, enemy, targets)),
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
            let actor = battle.actor_mut(enemy);
            if let Some(charge) = &params.charge {
                tick_skill(actor, "1", charge.initial);
            }
            if let Some(call) = params.hidden.as_ref().and_then(|h| h.call.as_ref()) {
                tick_skill(actor, "2", call.initial);
            }
            tick_charge(battle, enemy, params);
            if let Some((interval, amount)) = params.hidden.as_ref().and_then(|h| h.link) {
                links(battle, enemy, interval.max(CLIP_FRAME), amount);
            }
        }
    }),
    // Both skills take the place of an attack, each with a trigger of its own.
    attack_turn: Some(|battle, enemy, ability, _| {
        let params = ability.config::<Params>()?;
        if let Some(turn) = params.charge.as_ref().and_then(|spec| cast_charge(battle, enemy, spec)) {
            return Some(turn);
        }
        cast_call(battle, enemy, params.hidden.as_ref()?.call.as_ref()?)
    }),
    ..Hooks::EMPTY
};
