use super::helpers::low_hp_buff;
use super::*;

/// Base radius of Rush's target search. It is multiplied by `range_radius` 1.5, giving 3 tiles.
const RUSH_SELECTOR: f64 = 2.;

#[derive(Clone, Debug)]
pub(super) struct Params {
    rush: Value,
    rush_family: u8,
    low_ratio: f64,
    attack: f64,
    rebirth: f64,
    rebirth_ratio: f64,
    invincible: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        rush: input.skill("Rush").clone(),
        rush_family: input.enemy_skill("Rush").family,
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

/// Whether the reid is rushing, in either form.
fn rushing(actor: &Actor) -> bool {
    actor.buffs().iter().any(|b| b.key == "ab:rush")
}

/// Its first form walking and rushing, then the reborn one walking and rushing.
fn mode(actor: &Actor) -> usize {
    2 * usize::from(actor.content().get::<Reborn>().is_some()) + usize::from(rushing(actor))
}

// Rebirth resets Rush to its initial cooldown and grants a window of invincibility.
fn finish(actor: &mut Actor, p: &Params) {
    let mode = mode(actor);
    actor.switch_enemy_mode(mode);
    actor.finish_enemy_rebirth(p.rebirth_ratio);
    set_skill_timer(actor, "Rush", num(&p.rush, "initCooldown", 0.));
    if p.invincible > 0. {
        let mut buff = Buff::new("ab:reborn:inv", Value::Null);
        buff.left = p.invincible;
        buff.flags = json!({"invulnerable": true});
        actor.put(buff);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, enemy, ability| {
        if let Some(p) = ability.config::<Params>() {
            low_hp_buff(battle, enemy, p.low_ratio, "atkPct", p.attack);
        }
        install_status_rejection(battle, enemy, 100, |actor, status| status == Status::Stun && stun_immune_cast(actor));
    }),
    // The first knock-out triggers rebirth.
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
    // The rebirth completes when its buff expires.
    buff_expired: Some(|battle, source, ability, key| {
        let actor = battle.actor_mut(source);
        if key == "ab:rush" {
            let mode = mode(actor);
            switch_mode(actor, mode);
        }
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
        let actor = battle.actor_mut(source);
        // Rush's timer stands still during a rush.
        let in_mode = !rushing(actor);
        tick_mode_skill(actor, "Rush", num(&p.rush, "initCooldown", 0.), in_mode, false);
    }),
    // Rush needs a ground target on the route ahead. It is never cast while blocked or during another rush, and
    // unblocked it does not have to wait for the attack interval.
    attack_turn: Some(|battle, source, ability, _| {
        let p = ability.config::<Params>().filter(|p| !p.rush.is_null())?;
        let actor = &battle.actors()[source];
        if rushing(actor)
            || !skill_turn::ready(actor, "Rush", num(&p.rush, "initCooldown", 0.))
            || !family::pickable(actor, p.rush_family)
            || !can_cast_skill(actor, battle.time(), "Rush")
        {
            return None;
        }
        let ahead = actor.route_tiles_ahead();
        let on_route = battle
            .enemy_skill_targets(source, skill_select_radius(&p.rush, actor, RUSH_SELECTOR, true))
            .into_iter()
            .filter(|&i| battle.low_ground(i) && ahead.contains(&battle.actors()[i].tile()));
        let target = helpers::nearest(battle, source, on_route)?;
        let actor = battle.actor_mut(source);
        // Rush has a 0.566667 s wind-up that attack speed can shorten but never lengthen; the rush starts when
        // it ends.
        let cast = Cast::AttackSpeed { clip: 17. / 30., max_scale: Some(1.) }.seconds(actor);
        // After the rebirth, a stun does not interrupt Rush's wind-up.
        let reborn = actor.content().get::<Reborn>().is_some();
        begin_skill_cast(actor, "Rush", num(&p.rush, "cooldown", 0.), cast, reborn);
        let bb = &p.rush["bb"];
        let (speed, duration) = (num(bb, "move_speed", 0.), num(bb, "duration", 0.));
        on_skill_event(battle, source, "Rush", cast, move |battle| {
            if battle.actors()[target].is_alive() {
                let tile = battle.actors()[target].tile();
                battle.actor_mut(source).insert_checkpoint(tile);
            }
            let mut buff = Buff::new("ab:rush", json!({"movePct": speed}));
            buff.left = duration;
            let actor = battle.actor_mut(source);
            actor.put(buff);
            let mode = mode(actor);
            actor.switch_enemy_mode(mode);
        });
        Some(cast)
    }),
    ..Hooks::EMPTY
};
