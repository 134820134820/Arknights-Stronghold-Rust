use super::*;
use simcore_engine::engine::DamageEvent;

const CHANNEL: &str = "ab:channel";

#[derive(Debug)]
pub(super) struct Params {
    skill: Value,
    range: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skill: input.skill("fire").clone(),
        range: num(input.record, "range", 2.5),
    }
}

#[derive(Debug)]
struct NoAttack(bool);

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let actor = battle.actor_mut(i);
        let mut buff = Buff::new(stealth::STEALTH_BUFF, Value::Null);
        buff.flags = json!({"stealth": true});
        buff.stealth_restore = 0.;
        buff.persist = true;
        actor.put(buff);
        actor.content_mut().insert(NoAttack(true));
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let skill = &ability.config::<Params>().unwrap().skill;
        let actor = battle.actor_mut(i);
        // The normal attack profile retains this tick-end value through the next attack phase.
        let stealthed = actor.stealthed();
        actor.content_mut().insert(NoAttack(stealthed));
        tick_cooldown(actor, num(skill, "initCooldown", 0.));
    }),
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        melee: true,
        suppress: actor
            .content()
            .get::<NoAttack>()
            .is_none_or(|state| state.0),
        ..Default::default()
    }),
    attack_turn: Some(cast),
    ..Hooks::EMPTY
};

fn cast(battle: &mut Battle, source: usize, ability: &EnemyAbility, _: bool) -> Option<f64> {
    let p = ability.config::<Params>().unwrap();
    let actor = &battle.actors()[source];
    if p.skill.is_null()
        || actor.stealthed()
        || !actor.can_cast_enemy_skill(battle.time(), true)
        || actor.buffs().iter().any(|buff| buff.key == CHANNEL)
        || actor
            .content()
            .get::<SkillCooldown>()
            .map_or(num(&p.skill, "initCooldown", 0.), |c| c.0)
            > 1e-9
    {
        return None;
    }
    let target = battle
        .enemy_skill_targets(source, p.range)
        .into_iter()
        .next()?;
    let bb = &p.skill["bb"];
    let duration = num(bb, "enemy_cnvsax[cd].duration", 0.);
    let interval = num(bb, "hit_interval", 0.5);
    if duration <= 0. || interval <= 0. {
        return None;
    }
    let mut left = (duration / interval + 1e-9).floor().max(1.) as u32;
    let scale = num(bb, "atk_scale", 0.);
    let burn = num(bb, "ep_damage_ratio", 0.);
    let cooldown = num(&p.skill, "cooldown", 0.).max(DT);
    let mut buff = Buff::new(CHANNEL, Value::Null);
    buff.hold_route_movement = true;
    buff.flags = json!({"disarm": true});
    buff.left = duration;
    battle.actor_mut(source).put(buff);
    battle.every_enemy_effect(source, interval, move |b| {
        let e = &b.actors()[source];
        if e.is_alive()
            && !e.flag(Flag::Silence)
            && !e.flag(Flag::Stun)
            && b.actors()[target].is_alive()
        {
            let atk = e.attack();
            helpers::hurt(b, Some(source), target, atk * scale, DamageType::Arts);
            if burn > 0. && b.actors()[target].is_alive() {
                let mut event = DamageEvent::new(
                    Some(source),
                    DamageType::Element,
                    b.actors()[source].attack() * burn,
                );
                event.element = Some("burn");
                event.tags.push("enemyAbility");
                b.deal_damage(target, event);
            }
            left -= 1;
            if left > 0 {
                return true;
            }
        }
        let e = b.actor_mut(source);
        e.remove(CHANNEL);
        e.content_mut().insert(SkillCooldown(cooldown));
        false
    });
    Some(0.)
}
