use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    duration: f64,
    defense: f64,
    res: f64,
    refraction: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        duration: input.talent_or("stone.duration", 0.),
        defense: input.talent_or("stone.def", 0.),
        res: input.talent_or("stone.magic_resistance", 0.),
        refraction: input.talent_or("refracting.magic_resistance", 0.),
    }
}

#[derive(Debug)]
struct KnockedOut;

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        install_status_rejection(battle, i, 100, |actor, status| status == Status::Levitate && actor.content().get::<KnockedOut>().is_some());
        battle
            .actor_mut(i)
            .set_enemy_attack_form(DamageType::Phys, true)
    }),
    before_tick: Some(|actor, ability| {
        refraction::update(actor, ability.config::<Params>().unwrap().refraction);
    }),
    prevent_death: Some(|battle, i, ability| {
        let p = ability.config::<Params>().unwrap();
        if p.duration <= 0. || battle.actors()[i].content().get::<KnockedOut>().is_some() {
            return false;
        }
        battle.cleanse_enemy_rebirth(i);
        let actor = battle.actor_mut(i);
        actor.content_mut().insert(KnockedOut);
        actor.set_full();
        let mut buff = Buff::new("ab:stone", json!({"defFlat": p.defense, "resFlat": p.res}));
        buff.flags =
            json!({"noMove": true, "selfBound": true, "unblockable": true, "noDisplace": true});
        buff.left = p.duration;
        actor.put(buff);
        true
    }),
    buff_expired: Some(|battle, i, _, key| {
        let actor = battle.actor_mut(i);
        if key == "ab:stone" && actor.is_alive() {
            actor.start_enemy_flight();
            actor.set_enemy_attack_form(DamageType::Arts, false);
            actor.restart_in_enemy_mode(2); // it flies
            let mut buff = Buff::new("ab:flight", Value::Null);
            buff.flags = json!({"noDisplace": true});
            buff.persist = true;
            actor.put(buff);
        }
    }),
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        no_air_targets: actor.is_flying(),
        suppress: actor.buffs().iter().any(|buff| buff.key == "ab:stone"),
        ..Default::default()
    }),
    ..Hooks::EMPTY
};
