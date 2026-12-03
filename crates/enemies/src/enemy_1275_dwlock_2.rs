use super::helpers::{area_allies, elem, hurt};
use super::*;

const CHANNEL: &str = "ab:channel";

#[derive(Debug)]
pub(super) struct Params {
    skill: Value,
    attack_element: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skill: input.skill("DeathEye").clone(),
        attack_element: input.talent_or("empty.attack@ep_damage_ratio", 0.),
    }
}

fn stop(actor: &mut Actor, cooldown: f64) {
    actor.remove(CHANNEL);
    if let Some(clock) = actor.content_mut().get_mut::<SkillCooldown>() {
        clock.0 = clock.0.max(cooldown);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    dealt: Some(|battle, source, target, ability, _, _| {
        if let Some(p) = ability.config::<Params>() {
            elem(
                battle,
                source,
                target,
                battle.actors()[source].attack() * p.attack_element,
                "apoptosis",
            );
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        if let Some(p) = ability.config::<Params>() {
            tick_cooldown(battle.actor_mut(source), num(&p.skill, "initCooldown", 0.));
        }
    }),
    attack_turn: Some(|battle, source, ability, _| {
        let skill = &ability.config::<Params>()?.skill;
        let actor = &battle.actors()[source];
        let left = actor
            .content()
            .get::<SkillCooldown>()
            .map_or(num(skill, "initCooldown", 0.), |cooldown| cooldown.0);
        if skill.is_null() || left > 1e-9 || !actor.can_cast_enemy_skill(battle.time(), true) {
            return None;
        }
        let range = actor.enemy_definition()?.range_radius;
        let range = if range > 0. { range } else { 2.5 };
        let target = *battle.enemy_skill_targets(source, range).first()?;
        let bb = &skill["bb"];
        let duration = num(bb, "hit_duration", 0.);
        let scale = num(bb, "atk_scale", 0.);
        let burst = num(bb, "ep_damage_ratio", 0.);
        let cooldown = num(skill, "cooldown", 0.).max(DT);
        let actor = battle.actor_mut(source);
        actor.content_mut().insert(SkillCooldown(cooldown));
        let mut buff = Buff::new(CHANNEL, Value::Null);
        buff.flags = json!({"disarm": true});
        buff.hold_route_movement = true;
        buff.left = duration;
        actor.put(buff);
        let mut pulses = 0.;
        battle.every_effect(1., false, move |battle| {
            let actor = &battle.actors()[source];
            if !actor.is_alive() {
                return false;
            }
            if actor.flag(Flag::Stun)
                || actor.flag(Flag::Silence)
                || !battle.actors()[target].is_alive()
            {
                stop(battle.actor_mut(source), cooldown);
                return false;
            }
            let amount = actor.attack() * scale;
            hurt(battle, Some(source), target, amount, DamageType::Arts);
            pulses += 1.;
            if pulses < duration {
                return true;
            }
            stop(battle.actor_mut(source), cooldown);
            let (x, y) = battle.actors()[target].position();
            let area: Vec<_> = area_allies(battle, source, x, y, 1.)
                .filter(|&i| i != target)
                .collect();
            for i in std::iter::once(target).chain(area) {
                elem(
                    battle,
                    source,
                    i,
                    battle.actors()[source].attack() * burst,
                    "apoptosis",
                );
            }
            false
        });
        Some(0.)
    }),
    ..Hooks::EMPTY
};
