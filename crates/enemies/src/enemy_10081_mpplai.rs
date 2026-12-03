use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    Avenger,
    Caster,
    Ghost,
}

#[derive(Debug, Default)]
struct Transform {
    form: Option<Form>,
    complete: bool,
    phys: f64,
    arts: f64,
}

#[derive(Debug)]
pub(super) struct Params {
    phys: f64,
    arts: f64,
    anger: f64,
    mods: [Value; 3],
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let threshold = |key| match input.talent_or(key, 4.) {
        0. => 4.,
        value => value,
    };
    Params {
        phys: threshold("Passive.phy_max_count"),
        arts: threshold("Passive.magic_max_count"),
        anger: input.talent_or("Mode_Fuchou_Anger.atk", 0.),
        mods: ["Fuchou", "Shushi", "Youling"].map(|form| {
            let stat = |key| input.talent_or(&format!("Mode_{form}_Passive.{key}"), 0.);
            json!({
                "hpFlat": stat("max_hp"), "atkFlat": stat("atk"),
                "defFlat": stat("def"), "resFlat": stat("magic_resistance"),
                "moveFlat": stat("move_speed"), "batPct": stat("base_attack_time"),
                "massFlat": stat("mass_level"),
            })
        }),
    }
}

fn change(actor: &mut Actor, form: Form) {
    let state = actor.content_mut().get_or_default::<Transform>();
    if state.form.is_some() || !actor.is_alive() {
        return;
    }
    actor.content_mut().get_or_default::<Transform>().form = Some(form);
    let mut buff = Buff::new("ab:change", Value::Null);
    buff.flags = json!({"noMove": true});
    buff.left = 2.;
    buff.persist = true;
    actor.put(buff);
}

fn complete(actor: &Actor) -> bool {
    actor
        .content()
        .get::<Transform>()
        .is_some_and(|state| state.complete)
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, _| {
        let actor = battle.actor_mut(i);
        let mut buff = Buff::new("ab:origin", Value::Null);
        buff.persist = true;
        buff.flags = json!({"noDisplace": true});
        actor.put(buff);
        install_status_rejection(battle, i, 100, |actor, status| {
            !complete(actor) && matches!(status, Status::Stun | Status::Cold | Status::Freeze | Status::Levitate)
        });
    }),
    incoming: Some(|battle, i, ability, event| {
        if complete(&battle.actors()[i]) {
            return;
        }
        event.cancel = true;
        let allied = event
            .source
            .or(event.credit)
            .is_some_and(|j| !battle.actors()[j].is_enemy());
        let actor = battle.actor_mut(i);
        let state = actor.content_mut().get_or_default::<Transform>();
        if !allied || state.form.is_some() {
            return;
        }
        let p = ability.config::<Params>().unwrap();
        match event.kind {
            DamageType::Phys => {
                state.phys += 1.;
                if state.phys >= p.phys {
                    change(actor, Form::Avenger);
                }
            }
            DamageType::Arts => {
                state.arts += 1.;
                if state.arts >= p.arts {
                    change(actor, Form::Caster);
                }
            }
            _ => (),
        }
    }),
    prevent_death: Some(|battle, i, _| {
        let actor = battle.actor_mut(i);
        if complete(actor) {
            return false;
        }
        actor.set_enemy_hp(1.);
        true
    }),
    blocked: Some(|battle, i, _, _| change(battle.actor_mut(i), Form::Ghost)),
    buff_expired: Some(|battle, i, ability, key| {
        let actor = battle.actor_mut(i);
        if key != "ab:change" || !actor.is_alive() {
            return;
        }
        let state = actor.content_mut().get_or_default::<Transform>();
        let form = state.form.unwrap();
        state.complete = true;
        actor.remove("ab:origin");
        let p = ability.config::<Params>().unwrap();
        let mut mods = p.mods[form as usize].clone();
        let bat = actor.enemy_definition().unwrap().bat;
        // enemy_mpplai_* MOVE_SPEED is an ADDITION: moveFlat as is (no conversion to a factor).
        mods["batPct"] = json!(num(&mods, "batPct", 0.) / bat);
        let mut buff = Buff::new("ab:form", mods);
        buff.persist = true;
        if form == Form::Ghost {
            buff.flags = json!({"unblockable": true});
        } else {
            let melee = form == Form::Avenger;
            actor.set_enemy_attack_form(
                if melee {
                    DamageType::Phys
                } else {
                    DamageType::Arts
                },
                melee,
            );
            actor.reset_attack_cooldown();
        }
        actor.put(buff);
        actor.clear_route();
    }),
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        max_targets: actor
            .content()
            .get::<Transform>()
            .and_then(|state| (state.complete && state.form == Some(Form::Caster)).then_some(2)),
        ..Default::default()
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let actor = battle.actor_mut(i);
        if !actor
            .content()
            .get::<Transform>()
            .is_some_and(|s| s.complete && s.form == Some(Form::Avenger))
        {
            return;
        }
        let anger = actor.buffs().iter().any(|buff| buff.key == "ab:anger");
        let low = actor.effective_hp_ratio() < 0.5;
        if low && !anger {
            let mut buff = Buff::new(
                "ab:anger",
                json!({"atkPct": ability.config::<Params>().unwrap().anger}),
            );
            buff.persist = true;
            actor.put(buff);
        } else if anger && !low {
            actor.remove("ab:anger");
        }
    }),
    ..Hooks::EMPTY
};
