use super::helpers::{area_allies_in_cross, elem};
use super::*;
use simcore_engine::engine::AttackType;
use simcore_model::math::hypot;

const CHANNEL: &str = "ab:channel";

#[derive(Clone, Debug)]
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

/// DeathEye starts one frame after the cast begins: a 0.6 s wind-up, a line thrown at 8 tiles per second, and
/// a final burst once the line is over.
const PRE_DELAY: f64 = 0.6;
const LINE_SPEED: f64 = 8.;
/// The line strikes as it connects and then every second for `hit_duration`.
const PULSE: f64 = 1.;

pub(super) const HOOKS: Hooks = Hooks {
    // Normal attacks also deal apoptosis injury.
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
            tick_skill(battle.actor_mut(source), "DeathEye", num(&p.skill, "initCooldown", 0.));
        }
    }),
    // DeathEye takes the place of an attack and locks one target for the whole channel.
    attack_turn: Some(|battle, source, ability, _| {
        let dt = battle.dt();
        let skill = &ability.config::<Params>()?.skill;
        let actor = &battle.actors()[source];
        let left = skill_timer(actor, "DeathEye").unwrap_or(num(skill, "initCooldown", 0.));
        if skill.is_null() || left > 1e-9 || !can_cast_skill(actor, battle.time(), "DeathEye") {
            return None;
        }
        let range = actor.enemy_definition()?.range_radius;
        let range = if range > 0. { range } else { 2.5 };
        let locked = battle.deployed_ref(*battle.enemy_skill_targets(source, range).first()?);
        let bb = &skill["bb"];
        let duration = num(bb, "hit_duration", 0.);
        let scale = num(bb, "atk_scale", 0.);
        let burst = num(bb, "ep_damage_ratio", 0.);
        let cooldown = num(skill, "cooldown", 0.);
        let now = battle.time();
        let actor = battle.actor_mut(source);
        // The group's length depends on the line, so the kit ends the cast itself.
        begin_skill(actor, "DeathEye", cooldown, f64::INFINITY);
        let serial = cast_serial(actor, "DeathEye");
        // If the target dies the line breaks, but the cast still lasts one attack interval from its start. It
        // then ends without the burst.
        let line_end = now + dt + actor.interval();
        let mut buff = Buff::new(CHANNEL, Value::Null);
        buff.flags = json!({"disarm": true});
        buff.hold_route_movement = true; // stops its walk, while waits on the route keep running
        buff.persist = true;
        actor.put(buff);
        let throw = now + dt + PRE_DELAY;
        let mut connect = f64::INFINITY;
        let mut pulses = None;
        battle.schedule_periodic(Cadence::delayed(dt), None, move |battle| {
            let now = battle.time();
            // Silence does not break it: the enemy is immune to silence while casting.
            if !cast_live(&battle.actors()[source], "DeathEye", serial) {
                battle.actor_mut(source).remove(CHANNEL);
                return false;
            }
            let Some(target) = locked.live(battle) else {
                if now + 1e-9 < line_end {
                    return true;
                }
                let actor = battle.actor_mut(source);
                actor.remove(CHANNEL);
                finish_skill_cast(actor, "DeathEye");
                return false;
            };
            if connect.is_infinite() && now + 1e-9 >= throw {
                let from = battle.actors()[source].position();
                let to = battle.actors()[target].position();
                connect = now + hypot(to.0 - from.0, to.1 - from.1) / LINE_SPEED;
                pulses = Some(Cadence::immediate(PULSE).starting(connect));
            }
            if pulses.as_mut().is_some_and(|c| c.due_before(now, connect + duration)) {
                let amount = battle.actors()[source].attack() * scale;
                if amount > 0. {
                    let mut hit = DamageEvent::classified(
                        Some(source), DamageType::Arts, amount,
                        DamagePath::Ranged,
                        AttackType::Buff,
                    );
                    hit.is_skill = true;
                    hit.tags.push("enemyAbility");
                    battle.deal_damage(target, hit);
                }
            }
            if now + 1e-9 < connect + duration {
                return true;
            }
            let actor = battle.actor_mut(source);
            actor.remove(CHANNEL);
            finish_skill_cast(actor, "DeathEye");
            // The burst hits everyone in the cross of tiles around the line's target, in order of deployment.
            // If the cross
            // missed the target itself, it is hit last.
            let mut hit: Vec<_> = area_allies_in_cross(battle, source, battle.actors()[target].tile()).collect();
            hit.sort_by_key(|&i| (battle.actors()[i].deployment(), i));
            if !hit.contains(&target) {
                hit.push(target);
            }
            for i in hit {
                if battle.actors()[i].is_alive() {
                    elem(battle, source, i, battle.actors()[source].attack() * burst, "apoptosis");
                }
            }
            false
        });
        Some(0.) // no cast time: the channel buff holds the enemy
    }),
    ..Hooks::EMPTY
};
