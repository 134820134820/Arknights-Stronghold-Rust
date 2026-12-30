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

#[derive(Clone, Debug)]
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
    // The transformation animation lasts 2 s and is stretched by slowdown, but the change itself always comes
    // 2 s after the start.
    const CLIP: f64 = 2.;
    const PRE_DELAY: f64 = 2.;
    actor.hold_turns(cast_turns(actor.frame(), Cast::Clip(CLIP).seconds(actor)));
    let mut buff = Buff::new("ab:change", Value::Null);
    buff.left = PRE_DELAY;
    buff.persist = true;
    buff.flags = json!({"invulnerable": true});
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
        // The original form is immune to these controls until the transformation completes.
        install_status_rejection(battle, i, 100, |actor, status| {
            use Status::{Cold, Fear, Freeze, Levitate, Sleep, Stun};
            !complete(actor) && matches!(status, Stun | Cold | Freeze | Levitate | Fear | Sleep)
        });
    }),
    incoming: Some(|battle, i, ability, event| {
        if complete(&battle.actors()[i]) {
            return;
        }
        event.cancel = true;
        let actor = battle.actor_mut(i);
        let state = actor.content_mut().get_or_default::<Transform>();
        if state.form.is_some() {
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
        // The modes of its later forms.
        actor.switch_enemy_mode(match form {
            Form::Avenger => 1,
            Form::Ghost => 2,
            Form::Caster => 3,
        });
        let p = ability.config::<Params>().unwrap();
        let mut mods = p.mods[form as usize].clone();
        let bat = actor.enemy_definition().unwrap().bat;
        // The form's move speed change is a flat addition.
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
        }
        actor.put(buff);
        actor.clear_route();
    }),
    lock_targets: Some(|battle, i, _, targets| {
        let actor = &battle.actors()[i];
        if actor.content().get::<Transform>().is_none_or(|s| !s.complete || s.form != Some(Form::Caster)) {
            return;
        }
        let mut current = battle.enemy_skill_targets(i, actor.enemy_definition().unwrap().range_radius);
        helpers::by_hatred_alone(battle, &mut current);
        current.truncate(2);
        if !current.is_empty() {
            *targets = current;
        }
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
        let low = actor.effective_hp_ratio() <= 0.5 + 1e-9;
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
