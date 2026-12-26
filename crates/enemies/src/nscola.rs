// The soda bottle takes periodic true
// damage equal to 120 per second, applied
// in steps of 12 every 0.1 s. Every 0.5
// s it gains a movement stack if it can
// move freely, up to 25 stacks. Immobilization,
// stun or blocking resets the count. When
// unblocked, each stack adds 30% movement
// speed, summed with its other percentage
// movement bonuses. Silence and stun
// do not stop either periodic check.
use super::*;

const DRAIN_INTERVAL: f64 = 0.1; // Time between self-damage ticks.
const SPEED: &str = "enemy_nscola[speed]";

#[derive(Clone, Debug)]
pub(super) struct Params {
    drain: f64,
    per: f64,
    max: f64,
    interval: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        drain: input.talent_or("Passive.fixed_value_damage", 120.) * DRAIN_INTERVAL,
        per: input.talent_or("Passive.enemy_nscola[speed].move_speed", 0.3),
        max: input.talent_or("Passive.enemy_nscola[speed].max_time", 25.),
        interval: input
            .talent_or("Passive.enemy_nscola[speed].interval", 0.5)
            .max(CLIP_FRAME),
    }
}

#[derive(Debug, Default)]
struct Soda {
    drain_clock: f64,
    speed_clock: f64,
    cur: f64,
}

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    let dt = battle.dt();
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let actor = battle.actor_mut(source);
    let held = actor.flag(Flag::Stun) || actor.flag(Flag::Bind) || actor.flag(Flag::NoMove);
    let blocked = actor.blocker().is_some();
    let s = actor.content_mut().get_or_default::<Soda>();
    s.drain_clock += dt;
    s.speed_clock += dt;
    let drain = s.drain_clock + 1e-9 >= DRAIN_INTERVAL;
    if drain {
        s.drain_clock -= DRAIN_INTERVAL;
    }
    let speed = s.speed_clock + 1e-9 >= p.interval;
    if speed {
        s.speed_clock -= p.interval;
        if held || blocked {
            s.cur = 0.;
        } else if s.cur < p.max {
            s.cur += 1.;
        }
    }
    let cur = s.cur;
    if speed && !blocked {
        let mut buff = Buff::new(SPEED, json!({"movePct": p.per * cur}));
        buff.persist = true;
        actor.put(buff);
    }
    if drain && p.drain > 0. {
        let mut hit = DamageEvent::new(None, DamageType::True, p.drain);
        hit.ignore_select = true;
        hit.can_dodge = false;
        hit.tags.push("nscolaDrain");
        // Each pulse deals 12 true damage without granting SP.
        // Fragility and damage reductions can still change the amount.
        hit.tags.push(simcore_engine::engine::DAMAGE_WITHOUT_MODIFY);
        hit.attack_type = simcore_engine::engine::AttackType::Buff;
        hit.no_sp = true;
        battle.deal_damage(source, hit);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    tick_hidden: true,
    ..Hooks::EMPTY
};
