use super::*;
use simcore_engine::engine::{AttackType, Calculation, hooks::AppliedModifier};
use simcore_model::math::{hypot, powi};

const SHIELD: &str = "boss:springShield";
const SHARE: &str = "boss:springShare";
const DASH: &str = "boss:dash";
const BOUNCE_RANGE: f64 = 1.7;
const BOUNCE_FALLOFF: f64 = 0.8;
const COMBO_HITS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Arts,
    Element,
    Hits,
}

#[derive(Debug)]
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

#[derive(Debug)]
struct Special {
    every: u32,
    times: usize,
    erosion: f64,
    scale: f64,
}

#[derive(Debug, Default)]
struct ShieldState {
    down_at: Option<f64>,
    attacks: u32,
}

#[derive(Debug)]
struct Dash {
    until: f64,
    speed: f64,
    gun: usize,
    hit: Vec<usize>,
}

#[derive(Debug, Default)]
struct DashState(Option<Dash>);

pub(super) fn read(input: AbilityInput<'_>) -> Spring {
    let form = match input.key {
        "enemy_9019_actrpb" => Form::Element,
        "enemy_9020_actrpc" => Form::Hits,
        _ => Form::Arts,
    };
    let skill = input.skill("1");
    let sp = num(skill, "spCost", 0.);
    Spring {
        form,
        scale: input.talent_or("1.damage_scale", 1.),
        ratio: input.talent_or("1.shield_ratio", 0.),
        hits: input.talent_or("1.block_damage_max_times", 0.) as i32,
        regenerate_after: input.talent_or("1.regenerate_duration", 0.),
        counter_scale: input.talent_or("1.atk_scale", 0.),
        counter_erosion: input.talent_or("1.ep_damage_ratio", 0.),
        special: (!skill.is_null()).then(|| Special {
            every: if sp > 0. {
                (sp as u32).saturating_add(1)
            } else {
                3
            },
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

// actrpb_t_1 / actrpc_t_1: when the shield breaks, [renegerate] / [regenerate] is created with abnormalFlags SILENCED for
// regenerate_duration (ON_BUFF_FINISH ClearEnemySp); actrpa_t_1[regenerate] has no silence.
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
    let mut counter = DamageEvent::new(None, DamageType::Phys, attack * config.counter_scale);
    counter.credit = Some(i);
    counter.attack_type = AttackType::Addition;
    counter.calculation = Calculation::Precomputed;
    counter.ignore_select = true;
    counter.tags = vec!["springCounter"];
    counter.on_applied(counter_erosion);
    battle.deal_damage(target, counter);
}

fn counter_erosion(battle: &mut Battle, target: usize, hit: &DamageEvent) {
    let Some(i) = hit.credit else { return };
    let actor = &battle.actors()[i];
    let Some(config) = spring(actor) else { return };
    let mut rider = DamageEvent::new(
        Some(i),
        DamageType::Element,
        actor.attack() * config.counter_erosion,
    );
    rider.element = Some("erosion");
    rider.ignore_select = true;
    rider.tags = vec!["enemyAbility", "springCounter"];
    battle.deal_damage(target, rider);
}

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

pub(super) fn start_dash(b: &mut Battle, i: usize, gun: usize, duration: f64, speed: f64) {
    let until = b.time() + duration;
    let actor = b.actor_mut(i);
    actor.content_mut().get_or_default::<DashState>().0 = Some(Dash {
        until,
        speed,
        gun,
        hit: Vec::new(),
    });
    let mut buff = Buff::new(DASH, Value::Null);
    buff.left = duration;
    buff.flags = json!({"invulnerable":true,"noMove":true,"unblockable":true,"disarm":true});
    actor.put(buff);
}

fn dash(b: &mut Battle, i: usize) {
    let now = b.time();
    if b.actors()[i].displacement_active(now) {
        return;
    }
    let Some(mut dash) = b
        .actor_mut(i)
        .content_mut()
        .get_mut::<DashState>()
        .and_then(|state| state.0.take())
    else {
        return;
    };
    let from = b.actors()[i].position();
    let target = if b.actors()[dash.gun].alive {
        Some(b.actors()[dash.gun].position())
    } else {
        b.actors()
            .iter()
            .filter(|a| a.alive && super::gun::is_gun(a))
            .map(Actor::position)
            .min_by(|a, c| distance(from, *a).total_cmp(&distance(from, *c)))
    };
    if let Some(target) = target {
        let speed = b.actors()[i].movement_speed() * dash.speed * 0.5 * DT; // MOVE_SCALE
        b.actor_mut(i).step_toward(target, speed);
    }
    let amount = b.actors()[i].attack();
    super::gun::trample(b, i, &mut dash.hit, amount);
    let actor = b.actor_mut(i);
    if now >= dash.until {
        actor.remove(DASH);
        actor.clear_route();
    } else {
        actor.content_mut().get_or_default::<DashState>().0 = Some(dash);
    }
}

fn distance((x, y): (f64, f64), (tx, ty): (f64, f64)) -> f64 {
    hypot(x - tx, y - ty)
}

fn special_attack(
    b: &mut Battle,
    i: usize,
    form: Form,
    config: &Special,
    targets: &[(usize, u32)],
) {
    // The special attack is an EnemySkill with _ignoreSilence 0: a silenced spring keeps its full count and casts
    // on its first attack after the silence ends ([ASSUMED] attacks while silenced do not count past full).
    let silenced = b.actors()[i].flag(Flag::Silence);
    let Some(state) = b.actor_mut(i).content_mut().get_mut::<ShieldState>() else {
        return;
    };
    if state.down_at.is_some() {
        return;
    }
    state.attacks = (state.attacks + 1).min(config.every);
    if state.attacks < config.every || silenced {
        return;
    }
    state.attacks = 0;
    let Some((target, _)) = targets.iter().find(|&&(j, _)| b.actors()[j].alive) else {
        return;
    };
    let mut target = *target;
    if form == Form::Hits {
        for _ in 0..COMBO_HITS {
            let amount = b.actors()[i].attack() * config.scale;
            super::helpers::hurt(b, Some(i), target, amount, DamageType::Phys);
            if !b.actors()[target].alive {
                break;
            }
        }
        return;
    }
    let mut hit = Vec::new();
    for hop in 0..config.times {
        hit.push(target);
        if hop > 0 {
            let attack = b.actors()[i].attack();
            super::helpers::hurt(
                b,
                Some(i),
                target,
                attack * powi(BOUNCE_FALLOFF, hop as i32),
                DamageType::Phys,
            );
        }
        let attack = b.actors()[i].attack();
        super::helpers::elem(b, i, target, attack * config.erosion, "erosion");
        let pos @ (x, y) = b.actors()[target].position();
        let next = super::helpers::area_allies(b, i, x, y, BOUNCE_RANGE)
            .filter(|j| !hit.contains(j))
            .min_by(|&a, &c| {
                let (a, c) = (&b.actors()[a], &b.actors()[c]);
                distance(pos, a.position())
                    .total_cmp(&distance(pos, c.position()))
                    .then_with(|| c.s.taunt.total_cmp(&a.s.taunt))
                    .then_with(|| c.aggro_order().cmp(&a.aggro_order()))
            });
        let Some(next) = next else { break };
        target = next;
    }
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
            battle.hooks_mut().on_modifier_applied.on_owned(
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
    prepare_strike: Some(|b, i, _, targets, _| super::gun::aim(b, i, targets)),
    after_attack: Some(|b, i, ability, targets| {
        if let Some((config, skill)) = ability
            .config::<Spring>()
            .and_then(|config| config.special.as_ref().map(|skill| (config, skill)))
            .filter(|(config, _)| config.form != Form::Arts)
        {
            special_attack(b, i, config.form, skill, targets);
        }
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
        dash(battle, i);
    }),
    supports_child: true,
    ..Hooks::EMPTY
};
