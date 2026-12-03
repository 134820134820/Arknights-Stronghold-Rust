use super::helpers::low_hp_buff;
use super::*;

const RUSH_RADIUS: f64 = 3.;
const REBORN: &str = "ab:reborn";

#[derive(Debug)]
pub(super) struct Params {
    rush: Value,
    low_ratio: f64,
    attack: f64,
    rebirth: f64,
    rebirth_ratio: f64,
    invincible: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        rush: input.skill("Rush").clone(),
        low_ratio: input.talent_or("atkup.hp_ratio", 0.5),
        attack: input
            .talent("AtkUp.atk")
            .unwrap_or_else(|| input.talent_or("atkup.atk", 0.)),
        rebirth: input.talent_or("Reborn.duration", 0.),
        rebirth_ratio: input.talent_or("Reborn.hp_ratio", 0.5),
        invincible: input.talent_or("Reborn.invincible", 0.),
    }
}

#[derive(Debug)]
struct Reborn;

fn finish(actor: &mut Actor, p: &Params) {
    actor.finish_enemy_rebirth(p.rebirth_ratio);
    actor
        .content_mut()
        .insert(SkillCooldown(num(&p.rush, "initCooldown", 0.)));
    if p.invincible > 0. {
        let mut buff = Buff::new("ab:reborn:inv", Value::Null);
        buff.left = p.invincible;
        buff.flags = json!({"invulnerable": true});
        actor.put(buff);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    taken: Some(|battle, source, ability, _, _| {
        if let Some(p) = ability.config::<Params>() {
            low_hp_buff(battle.actor_mut(source), p.low_ratio, p.attack);
        }
    }),
    prevent_death: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return false;
        };
        let actor = battle.actor_mut(source);
        if actor.content().get::<Reborn>().is_some() {
            return false;
        }
        actor.content_mut().insert(Reborn);
        start_rebirth(battle, source, p.rebirth, None);
        if p.rebirth <= 0. {
            finish(battle.actor_mut(source), p);
        }
        true
    }),
    buff_expired: Some(|battle, source, ability, key| {
        let actor = battle.actor_mut(source);
        if key == REBORN
            && actor.is_alive()
            && let Some(p) = ability.config::<Params>()
        {
            finish(actor, p);
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>().filter(|p| !p.rush.is_null()) else {
            return;
        };
        let now = battle.time();
        let actor = battle.actor_mut(source);
        if !tick_cooldown(actor, num(&p.rush, "initCooldown", 0.))
            || actor.blocker().is_some()
            || !actor.can_cast_enemy_skill(now, false)
        {
            return;
        }
        let ahead = actor.route_tiles_ahead();
        if !battle
            .enemy_skill_targets(source, RUSH_RADIUS)
            .into_iter()
            .any(|i| battle.low_ground(i) && ahead.contains(&battle.actors()[i].tile()))
        {
            return;
        }
        let actor = battle.actor_mut(source);
        actor
            .content_mut()
            .insert(SkillCooldown(num(&p.rush, "cooldown", 0.).max(DT)));
        let bb = &p.rush["bb"];
        let mut buff = Buff::new(
            "ab:rush",
            json!({"movePct": num(bb, "move_speed", 0.)}), // enemy_reid_switch_mode MULTIPLIER
        );
        buff.left = num(bb, "duration", 0.);
        actor.put(buff);
    }),
    ..Hooks::EMPTY
};
