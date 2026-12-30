use super::*;

const TAKEOFF: &str = "ab:takeoff";
const TRIGGER: &str = "ab:takeoffTrigger";
const TRIGGER_INTERVAL: f64 = 0.33;

pub(super) fn read(input: AbilityInput<'_>) -> family::EnemySkill {
    input.enemy_skill("TakeOff")
}

/// Blocked as the trigger looks, the balloon goes up and the trigger is spent.
fn take_off(battle: &mut Battle, source: usize, _: &Buff) {
    let actor = &battle.actors()[source];
    let Some(picked) = actor.enemy_ability().and_then(|a| a.config::<family::EnemySkill>()) else {
        return;
    };
    if actor.blocker().is_none() {
        return;
    }
    let bb = &picked.record["bb"];
    let mut flight = Buff::new(
        TAKEOFF,
        json!({"movePct": num(bb, "balloon_s[fly].move_speed", 0.)}),
    );
    flight.left = num(bb, "duration", 0.);
    flight.flags = json!({"unblockable": true, "float": true, "noDisplace": true});
    let actor = battle.actor_mut(source);
    actor.remove(TRIGGER);
    actor.put(flight);
    actor.switch_enemy_mode(1); // aloft, without an attack
    let mut brake = Buff::new("ab:takeoffBrake", json!({"moveMul": 0.1}));
    brake.left = 1.5;
    actor.put(brake);
    battle.release(source);
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        if let Some(picked) = ability.config::<family::EnemySkill>().filter(|s| !s.record.is_null()) {
            tick_skill(battle.actor_mut(source), "TakeOff", num(&picked.record, "initCooldown", 0.));
        }
    }),
    // TakeOff is cast only while blocked, in place of a ready melee attack.
    attack_turn: Some(|battle, source, ability, _| {
        let picked = ability.config::<family::EnemySkill>().filter(|s| !s.record.is_null())?;
        let skill = &picked.record;
        let actor = &battle.actors()[source];
        if !skill_turn::ready(actor, "TakeOff", num(skill, "initCooldown", 0.))
            || !picked.pickable(actor)
            || !can_cast_skill(actor, battle.time(), "TakeOff")
        {
            return None;
        }
        let actor = battle.actor_mut(source);
        // TakeOff is treated as an instant cast.
        begin_skill(actor, "TakeOff", num(skill, "cooldown", 0.), 0.);
        if !actor.buffs().iter().any(|buff| buff.key == TRIGGER) {
            let mut trigger = Buff::new(TRIGGER, Value::Null);
            trigger.persist = true;
            trigger.ticker = Some(Cadence::delayed(TRIGGER_INTERVAL).ticker(0., take_off));
            actor.put(trigger);
        }
        Some(0.)
    }),
    // When the flight ends, it lands slowly and stays unblockable until it is down.
    buff_expired: Some(|battle, source, _, key| {
        let actor = battle.actor_mut(source);
        if key == TAKEOFF && actor.is_alive() {
            switch_mode(actor, 0);
            let mut brake = Buff::new("ab:landing", json!({"moveMul": 0.1})); // moves at 10% speed while landing
            brake.left = 40. / 30.;
            brake.flags = json!({"unblockable": true});
            actor.put(brake);
        }
    }),
    ..Hooks::EMPTY
};
