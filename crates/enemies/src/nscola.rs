// No JS kit (fid3 or upstream dev). 开天汽水瓶 enemy_10146_nscola, from the real game:
// - talent Passive.fixed_value_damage 120; Passive.enemy_nscola[speed].move_speed 0.3, .max_time 25, .interval 0.5;
// - prefab Talents/Passive: PassiveBuffAbility with enemy_nscola[passive] (trigger interval 0.1) and
//   enemy_nscola[speed] (MOVE_SPEED formulaItem 1 = MULTIPLIER; its blackboard keys are stripped of the buff key, so
//   `interval` 0.5 is its trigger interval); neither is silenceable nor stunnable;
// - enemy_nscola[passive]: value = fixed_value_damage x interval (0.1); each trigger NoSourceDamage PURE value,
//   _damageWithoutModify, to the owner: 12 every 0.1 s (handbook 「持续损失生命」);
// - enemy_nscola[speed] each trigger: UNMOVABLE, blocked or stunned → cur_time = 0, else cur_time + 1 while below
//   max_time; then if not blocked: MOVE_SPEED MULTIPLIER = move_speed x cur_time.
// The MULTIPLIER goes to movePct (summed with the other MULTIPLIERs, engine round 4).
use super::*;

const DRAIN_INTERVAL: f64 = 0.1; // enemy_nscola[passive] triggerInterval / default interval.
const SPEED: &str = "enemy_nscola[speed]";

#[derive(Debug)]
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
            .max(DT),
    }
}

#[derive(Debug, Default)]
struct Soda {
    drain_clock: f64,
    speed_clock: f64,
    cur: f64,
}

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let actor = battle.actor_mut(source);
    let held = actor.flag(Flag::Stun) || actor.flag(Flag::Bind) || actor.flag(Flag::NoMove);
    let blocked = actor.blocker().is_some();
    let s = actor.content_mut().get_or_default::<Soda>();
    s.drain_clock += DT;
    s.speed_clock += DT;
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
        // enemy_nscola[passive] NoSourceDamage: PURE, _attackType BUFF, _ignoreForSp, _damageWithoutModify (a label
        // only; 脆弱 and cuts still change the 12, see DAMAGE_WITHOUT_MODIFY).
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
