use super::*;

// HP fills over the final fifth of rebirth.
const RECHARGE: f64 = REBIRTH * 0.2;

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
        refraction::update(actor, ability.config::<Params>().unwrap().refraction, true);
    }),
    prevent_death: Some(|battle, i, ability| {
        if ability.config::<Params>().unwrap().duration <= 0.
            || battle.actors()[i].content().get::<KnockedOut>().is_some()
        {
            return false;
        }
        battle.actor_mut(i).clear_unbalance();
        battle.cleanse_enemy_rebirth(i);
        let actor = battle.actor_mut(i);
        actor.content_mut().insert(KnockedOut);
        actor.restore_enemy_rebirth_progress(0.);
        enter_rebirth(battle, i);
        true
    }),
    buff_tick: Some(|battle, i, _, key| {
        if key == REBORN {
            let dt = battle.dt();
            let actor = battle.actor_mut(i);
            let left = actor.buffs().iter().find(|b| b.key == REBORN).unwrap().left;
            actor.restore_enemy_rebirth_progress(1. - (left - dt) / RECHARGE);
        }
    }),
    buff_expired: Some(|battle, i, ability, key| {
        if !battle.actors()[i].is_alive() {
            return;
        }
        if key == REBORN {
            battle.actor_mut(i).set_full();
            let p = ability.config::<Params>().unwrap();
            let mut buff = Buff::new("ab:stone", json!({"defFlat": p.defense, "resFlat": p.res}));
            buff.flags =
                json!({"noMove": true, "selfBound": true, "unblockable": true, "noDisplace": true});
            buff.left = p.duration;
            battle.actor_mut(i).put(buff);
        } else if key == "ab:stone" {
            battle.after_effect(20. / 30., false, move |battle| {
                let actor = battle.actor_mut(i);
                if !actor.is_alive() {
                    return;
                }
                actor.start_enemy_flight();
                actor.set_enemy_attack_form(DamageType::Arts, false);
                actor.switch_enemy_mode(2);
                let mut buff = Buff::new("ab:flight", Value::Null);
                buff.flags = json!({"noDisplace": true});
                buff.persist = true;
                actor.put(buff);
            });
        }
    }),
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        no_air_targets: actor.is_flying(),
        suppress: actor.buffs().iter().any(|buff| buff.key == "ab:stone" || buff.key == REBORN),
        ..Default::default()
    }),
    ..Hooks::EMPTY
};
