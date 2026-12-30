use super::helpers::missile;
use super::skill_sp::{self, SpSkill};
use super::*;
use simcore_engine::engine::{AttackType, Deployment, EnemyShotTarget, Payload, hooks::AppliedModifier};
use simcore_model::{
    grid::Tile,
    math::{hypot, powi},
};

const SHIELD: &str = "boss:springShield";
const SHARE: &str = "boss:springShare";
const DASH: &str = "boss:dash";
const BOUNCE_RANGE: f64 = 1.7;
/// Attack multiplier for each bounce.
const BOUNCE_FALLOFF: f64 = 0.8;
/// The bounce shot's 3 s clip scales with attack speed, in both directions; the shot leaves at 1.7 s.
const BOUNCE_CLIP: f64 = 3.;
const BOUNCE_ON_ATTACK: f64 = 1.7;
/// Projectile speed to the first target, then between bounces.
const BOUNCE_SPEED: [f64; 2] = [15., 6.];
/// The volley's 6.966667 s clip scales with attack speed, in both directions. It fires ten shots,
/// from 1.033333 s every 0.5 s.
const VOLLEY_CLIP: f64 = 209. / 30.;
const VOLLEY_SHOTS: usize = 10;
const VOLLEY_FIRST: f64 = 31. / 30.;
const VOLLEY_GAP: f64 = 0.5;
const VOLLEY_SPEED: f64 = 10.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Arts,
    Element,
    Hits,
}

#[derive(Clone, Debug)]
pub(super) struct Spring {
    form: Form,
    scale: f64,
    ratio: f64,
    hits: i32,
    regenerate_after: f64,
    counter_scale: f64,
    counter_erosion: f64,
    special: Option<Special>,
}

/// A skill cast by SP, with its own attack.
#[derive(Clone, Debug)]
struct Special {
    skill: SpSkill,
    times: usize,
    erosion: f64,
    scale: f64,
}

#[derive(Debug, Default)]
struct ShieldState {
    down_at: Option<f64>,
}

#[derive(Debug)]
struct Dash {
    until: f64,
    gun: usize,
    /// Where the leader stood when the spring last set its course, and when it looks again.
    goal: Tile,
    look: Schedule,
    offset: (f64, f64),
}

/// How often a running spring looks where its leader is, and how far off the tile centres it may run. It keeps after the
/// leader until the time runs out.
const DASH_LOOK: f64 = 0.25;
const DASH_OFFSET: f64 = 0.4;

#[derive(Debug, Default)]
struct DashState(Option<Dash>);

pub(super) fn read(input: AbilityInput<'_>) -> Spring {
    let form = match input.key {
        "enemy_9019_actrpb" => Form::Element,
        "enemy_9020_actrpc" => Form::Hits,
        _ => Form::Arts,
    };
    let skill = input.skill("1");
    Spring {
        form,
        scale: input.talent_or("1.damage_scale", 1.),
        ratio: input.talent_or("1.shield_ratio", 0.),
        hits: input.talent_or("1.block_damage_max_times", 0.) as i32,
        regenerate_after: input.talent_or("1.regenerate_duration", 0.),
        counter_scale: input.talent_or("1.atk_scale", 0.),
        counter_erosion: input.talent_or("1.ep_damage_ratio", 0.),
        special: (!skill.is_null()).then(|| Special {
            skill: SpSkill::read(&input, "1"),
            times: num(&skill["bb"], "times", 1.).max(1.).ceil() as usize,
            erosion: num(&skill["bb"], "ep_damage_ratio", 0.),
            scale: num(&skill["bb"], "atk_scale", 0.),
        }),
    }
}

fn spring(actor: &Actor) -> Option<&Spring> {
    actor.enemy_ability()?.config::<Spring>()
}

pub(super) fn is_spring(actor: &Actor) -> bool {
    spring(actor).is_some()
}

fn raise(battle: &mut Battle, i: usize, config: &Spring) {
    let actor = battle.actor_mut(i);
    actor.remove(REGENERATING);
    actor.content_mut().insert(ShieldState::default());
    // When regeneration ends, SP is emptied, then the shield comes back.
    if config.special.is_some() {
        skill_sp::clear(actor);
    }
    let mut buff = Buff::new(SHIELD, Value::Null);
    buff.persist = true;
    buff.injury.keep_empty_shield = true;
    match config.form {
        Form::Arts => {
            buff.set_absorption(actor.effective_max_hp() * config.ratio);
            buff.injury.shield_types = Some(&[DamageType::Arts]);
        }
        Form::Hits => buff.shield = config.hits,
        Form::Element => {}
    }
    buff.injury.adjust = Some(scale_hit);
    buff.injury.observe = Some(observe_shield);
    actor.put(buff);
}

// Breaking the shield silences the upgraded variants for regenerate_duration and
// clears their SP when regeneration ends. The base variant regenerates without silence.
const REGENERATING: &str = "actrp:regenerating";

fn drop_shield(b: &mut Battle, i: usize) {
    let now = b.time();
    let silence = spring(&b.actors()[i])
        .filter(|config| config.form != Form::Arts)
        .map(|config| config.regenerate_after);
    let a = b.actor_mut(i);
    a.remove(SHIELD);
    if let Some(duration) = silence.filter(|d| *d > 0.) {
        let mut buff = Buff::new(REGENERATING, Value::Null);
        buff.left = duration;
        buff.flags = json!({"silence": true});
        a.put(buff);
    }
    if let Some(state) = a.content_mut().get_mut::<ShieldState>() {
        state.down_at = Some(now);
    }
}

fn normal_phys(hit: &DamageEvent) -> bool {
    hit.kind == DamageType::Phys && hit.attack_type == AttackType::Normal
}

fn scale_hit(actor: &Actor, hit: &DamageEvent, amount: &mut f64) {
    let Some(config) = spring(actor) else { return };
    if (config.form == Form::Arts && normal_phys(hit))
        || (config.form == Form::Element && matches!(hit.kind, DamageType::Phys | DamageType::Arts))
    {
        *amount *= config.scale;
    }
}

fn observe_shield(battle: &mut Battle, i: usize, buff: &Buff, hit: &DamageEvent, _: f64, _: bool) {
    let a = &battle.actors()[i];
    let Some(config) = spring(a) else { return };
    if (config.form == Form::Arts && buff.absorption() <= 1e-6)
        || (config.form == Form::Hits && buff.shield == 0)
    {
        drop_shield(battle, i);
        return;
    }
    if config.form != Form::Arts || !normal_phys(hit) {
        return;
    }
    let Some(target) = hit.source.filter(|&j| battle.actors()[j].alive) else {
        return;
    };
    let attack = a.attack();
    let mut counter = DamageEvent::classified(
        None, DamageType::Phys, attack * config.counter_scale,
        DamagePath::NotApplicable,
        AttackType::Addition,
    );
    counter.attribute_to(Some(i));
    counter.ignore_select = true;
    counter.tags = vec!["springCounter"];
    counter.on_applied(counter_erosion);
    battle.deal_damage(target, counter);
}

// Runs after the hit's HP loss has settled, including the target's death check.
fn counter_erosion(battle: &mut Battle, target: usize, hit: &DamageEvent) {
    let Some(i) = hit.credit else { return };
    let actor = &battle.actors()[i];
    let Some(config) = spring(actor) else { return };
    let mut rider = DamageEvent::classified(
        Some(i),
        DamageType::Element,
        actor.attack() * config.counter_erosion,
        DamagePath::NotApplicable,
        AttackType::None,
    );
    rider.element = Some("erosion");
    rider.ignore_select = true;
    rider.tags = vec!["enemyAbility", "springCounter"];
    battle.deal_damage(target, rider);
}

// The damage left after injury effects goes to the living gun with the highest attack priority.
fn transfer(battle: &mut Battle, amount: f64, credit: Option<usize>, hit: Option<&DamageEvent>) {
    if amount <= 0.
        || hit.is_some_and(|d| d.tags.contains(&"hpLoss") || d.tags.contains(&"springShare"))
    {
        return;
    }
    let credit = credit.filter(|&i| !battle.actors()[i].is_enemy());
    let gun = battle
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.alive && super::gun::is_gun(a))
        .max_by(|(i, a), (j, c)| {
            a.s.taunt
                .total_cmp(&c.s.taunt)
                .then_with(|| a.aggro_order().cmp(&c.aggro_order()))
                .then_with(|| j.cmp(i))
        })
        .map(|(i, _)| i);
    if let Some(i) = gun {
        battle.lose_hp_credited(i, amount, DamageType::True, None, credit, &[]);
    }
}

/// Called by the leader, the spring drops what it does and runs over the ground to it, faster, invincible and without its
/// abilities. One with no way there stays as it is.
pub(super) fn start_dash(b: &mut Battle, i: usize, gun: usize, duration: f64, speed: f64) {
    let now = b.time();
    let goal = b.actors()[gun].tile();
    let offset = (
        (2. * b.rng_draw() - 1.) * DASH_OFFSET,
        (2. * b.rng_draw() - 1.) * DASH_OFFSET,
    );
    if b.trace_ground_tile(i, goal, offset).is_none() {
        return;
    }
    let actor = b.actor_mut(i);
    interrupt_casts(actor);
    actor.set_held_turns(0);
    actor.content_mut().get_or_default::<DashState>().0 = Some(Dash {
        until: now + duration,
        gun,
        goal,
        look: Cadence::delayed(DASH_LOOK).starting(now),
        offset,
    });
    let mut buff = Buff::new(DASH, json!({"movePct":speed}));
    buff.left = duration;
    buff.flags = json!({"invulnerable":true,"unblockable":true,"disarm":true,"silence":true});
    actor.put(buff);
}

fn dash(b: &mut Battle, i: usize) {
    let now = b.time();
    let Some(mut dash) = b
        .actor_mut(i)
        .content_mut()
        .get_mut::<DashState>()
        .and_then(|state| state.0.take())
    else {
        return;
    };
    let mut lost = false;
    if dash.look.due(now) {
        let leader = &b.actors()[dash.gun];
        lost = !leader.alive;
        let goal = leader.tile();
        if !lost && goal != dash.goal {
            dash.goal = goal;
            lost = b.trace_ground_tile(i, goal, dash.offset).is_none();
        }
    }
    let amount = b.actors()[i].attack();
    super::gun::trample(b, i, true, amount);
    if lost || now >= dash.until - 1e-9 {
        super::gun::trample(b, i, false, 0.);
        b.stop_trace(i);
        let actor = b.actor_mut(i);
        actor.remove(DASH);
        actor.clear_route();
        actor.reattach_attacks();
    } else {
        b.actor_mut(i).content_mut().get_or_default::<DashState>().0 = Some(dash);
    }
}

fn distance((x, y): (f64, f64), (tx, ty): (f64, f64)) -> f64 {
    hypot(x - tx, y - ty)
}

/// The element form's skill: a projectile flies at the target and bounces from each target it reaches to the
/// nearest other ally within BOUNCE_RANGE, `times` reaches in all. Each reach strikes for 1 x ATK physical, times
/// BOUNCE_FALLOFF for each bounce before it, and adds elemental damage (`ep_damage_ratio`).
fn cast_bounce(b: &mut Battle, i: usize, special: &Special, target: usize) -> f64 {
    let cast = Cast::AttackSpeed { clip: BOUNCE_CLIP, max_scale: None };
    let seconds = special.skill.cast(b.actor_mut(i), cast);
    let (times, erosion) = (special.times, special.erosion);
    on_skill_event(b, i, special.skill.timer(), cast.at(&b.actors()[i], BOUNCE_ON_ATTACK), move |b| {
        let shot = b.payload(i);
        let first = b.deployed_ref(target);
        b.enemy_projectile(i, EnemyShotTarget::Homing(target), BOUNCE_SPEED[0], true, move |b, hit, x, y| {
            bounce(b, shot, hit.ok_or((x, y)), vec![first], times, erosion);
        });
    });
    seconds
}

fn bounce(b: &mut Battle, shot: Payload, target: Result<usize, (f64, f64)>, hit: Vec<Deployment>, times: usize, erosion: f64) {
    let hop = hit.len() - 1;
    if let Ok(target) = target {
        missile(b, shot, target, powi(BOUNCE_FALLOFF, hop as i32), DamageType::Phys);
        if let Some(source) = shot.source(b) {
            super::helpers::elem(b, source, target, shot.attack(b) * erosion, "erosion");
        }
    }
    if hit.len() >= times {
        return;
    }
    let pos @ (x, y) = target.map_or_else(|point| point, |j| b.actors()[j].position());
    let current = hit.last().and_then(|t| t.live(b));
    let next = super::helpers::area_allies(b, shot.source(b), x, y, BOUNCE_RANGE)
        .filter(|&j| Some(j) != current)
        .min_by(|&a, &c| {
            let repeated = hit.contains(&b.deployed_ref(a)).cmp(&hit.contains(&b.deployed_ref(c)));
            let (a, c) = (&b.actors()[a], &b.actors()[c]);
            repeated
                .then_with(|| distance(pos, a.position()).total_cmp(&distance(pos, c.position())))
                .then_with(|| c.s.taunt.total_cmp(&a.s.taunt))
                .then_with(|| c.aggro_order().cmp(&a.aggro_order()))
        });
    let Some(next) = next else { return };
    let lock = b.deployed_ref(next);
    shot.fly_from(b, pos, next, BOUNCE_SPEED[1], true, move |b, reached, x, y| {
        let mut hit = hit.clone();
        hit.push(lock);
        bounce(b, shot, reached.ok_or((x, y)), hit, times, erosion);
    });
}

/// The hit form's skill: a volley of homing projectiles at the target, each dealing physical damage at
/// `scale` x ATK.
fn cast_volley(b: &mut Battle, i: usize, special: &Special, target: usize) -> f64 {
    let cast = Cast::AttackSpeed { clip: VOLLEY_CLIP, max_scale: None };
    let seconds = special.skill.cast(b.actor_mut(i), cast);
    let scale = special.scale;
    for k in 0..VOLLEY_SHOTS {
        let at = cast.at(&b.actors()[i], VOLLEY_FIRST + VOLLEY_GAP * k as f64);
        on_skill_event(b, i, special.skill.timer(), at, move |b| {
            let shot = b.payload(i);
            b.enemy_projectile(i, EnemyShotTarget::Homing(target), VOLLEY_SPEED, false, move |b, hit, _, _| {
                if let Some(target) = hit.filter(|&j| b.actors()[j].is_alive()) {
                    missile(b, shot, target, scale, DamageType::Phys);
                }
            });
        });
    }
    seconds
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let Some(config) = ability.config::<Spring>() else {
            return;
        };
        let mut buff = Buff::new("boss:springUnblockable", Value::Null);
        buff.flags = json!({"unblockable":true});
        buff.persist = true;
        battle.actor_mut(i).put(buff);
        raise(battle, i, config);
        if config.form == Form::Arts {
            battle.hooks_mut().on_modifier_applied.to_unit(
                i,
                0,
                false,
                |b, source, credit, target, amount, applied| {
                    if b.hook_owner() != Some(target) {
                        return;
                    }
                    let hit = match applied {
                        AppliedModifier::Damage { damage, .. }
                        | AppliedModifier::Element { damage, .. } => Some(*damage),
                        AppliedModifier::Heal { .. } => None,
                    };
                    transfer(b, amount, source.or(credit), hit);
                },
            );
        } else {
            let mut share = Buff::new(SHARE, Value::Null);
            share.persist = true;
            share.injury.observe = Some(|b, _, _, hit, amount, cancelled| {
                if !cancelled {
                    transfer(b, amount, hit.source.or(hit.credit), Some(hit));
                }
            });
            battle.actor_mut(i).put(share);
        }
        if config.form == Form::Element {
            battle
                .hooks_mut()
                .on_element_burst
                .on_owned(i, 0, false, |b, _, _, target, _| {
                    if b.hook_owner() == Some(target)
                        && b.actors()[target]
                            .buffs()
                            .iter()
                            .any(|buff| buff.key == SHIELD)
                    {
                        drop_shield(b, target);
                    }
                });
        }
    }),
    lock_targets: Some(|b, i, _, targets| super::gun::aim(b, i, targets)),
    after_attack: Some(|b, i, ability, targets, _| {
        if ability.config::<Spring>().is_some_and(|config| config.special.is_some()) {
            skill_sp::on_attack(b, i, targets);
        }
    }),
    // The skill (SP cost 4 / 2) picks one target of its own, in a circle scaled by the range radius,
    // with the same priority as the attack.
    attack_turn: Some(|b, i, ability, _| {
        let config = ability.config::<Spring>()?;
        let special = config.special.as_ref()?;
        let e = &b.actors()[i];
        if !special.skill.available(e, b.time()) {
            return None;
        }
        let candidates = b.enemy_skill_targets(i, special.skill.select_radius(e, 1., true));
        let target = *super::helpers::by_defense(b, i, candidates).first()?;
        Some(match config.form {
            Form::Element => cast_bounce(b, i, special, target),
            Form::Hits => cast_volley(b, i, special, target),
            Form::Arts => unreachable!("enemy_9018_actrpa has no first skill"),
        })
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let Some(config) = ability.config::<Spring>() else {
            return;
        };
        if battle.actors()[i]
            .content()
            .get::<ShieldState>()
            .and_then(|state| state.down_at)
            .is_some_and(|down| battle.time() - down >= config.regenerate_after)
        {
            raise(battle, i, config);
        }
        if let Some(special) = &config.special {
            special.skill.tick(battle.actor_mut(i));
        }
        dash(battle, i);
    }),
    supports_child: true,
    ..Hooks::EMPTY
};
