use super::*;

const POWER: &str = "ab:rockPower";
const CHARGE: &str = "ab:rockCharge";
const OUTER: [&str; 2] = ["ab:rockShieldA", "ab:rockShieldB"];
const MAX_STACKS: usize = 6;

#[derive(Clone, Debug)]
pub(super) struct Params {
    amount: f64,
    hp: f64,
    aspd: f64,
    atk_per_stack: f64,
    refresh: Option<(f64, f64)>,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("RefreshShield");
    let bb = &skill["bb"];
    let refresh =
        (!skill.is_null()).then(|| (num(skill, "initCooldown", 0.), num(skill, "cooldown", 0.)));
    Params {
        amount: if refresh.is_some() {
            num(bb, "dynamic", 0.)
        } else {
            input.talent_or("shield.dynamic", 0.)
        },
        hp: num(bb, "max_hp", input.talent_or("shield.max_hp", 0.)),
        aspd: num(
            bb,
            "attack_speed",
            input.talent_or("shield.attack_speed", 0.),
        ),
        // An ATK multiplier: every stack adds the whole value.
        atk_per_stack: input.talent_need("charge.attack@enemy_mdrock_s_1[charge].atk"),
        refresh,
    }
}

/// RefreshShield is a 1.333333 s cast; the shield comes back 0.733333 s in.
const REFRESH_CAST: Cast = Cast::Clip(40. / 30.);
const REFRESH_AT: f64 = 22. / 30.;

/// The cast of RefreshShield still running, by its serial.
fn raise(actor: &mut Actor, params: &Params) {
    for key in OUTER {
        actor.put(helpers::arts_shield(key, Value::Null, params.amount));
    }
    actor.put(helpers::arts_shield(POWER, json!({"hpPct":params.hp, "aspd":params.aspd}), params.amount));
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        install_status_rejection(battle, i, 100, |actor, status| {
            status == Status::Sleep || status == Status::Stun && stun_immune_cast(actor)
        });
        if params.amount > 0. {
            raise(battle.actor_mut(i), params);
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        if let Some((initial, _)) = ability.config::<Params>().and_then(|params| params.refresh) {
            tick_skill(battle.actor_mut(i), "RefreshShield", initial);
        }
    }),
    // RefreshShield takes the place of a ready attack and needs no target. The shield comes back partway through
    // the cast.
    attack_turn: Some(|battle, i, ability, _| {
        let params = ability.config::<Params>()?;
        let (initial, cooldown) = params.refresh?;
        let actor = &battle.actors()[i];
        if !skill_turn::ready(actor, "RefreshShield", initial) || !can_cast_skill(actor, battle.time(), "RefreshShield") {
            return None;
        }
        let actor = battle.actor_mut(i);
        let seconds = REFRESH_CAST.seconds(actor);
        begin_skill_cast(actor, "RefreshShield", cooldown, seconds, true);
        let mut steady = Buff::new("ab:rockSteady", Value::Null);
        steady.flags = json!({"noDisplace": true});
        hold_during_cast(actor, "RefreshShield", steady);
        let at = REFRESH_CAST.at(actor, REFRESH_AT);
        on_skill_event(battle, i, "RefreshShield", at, move |battle| {
            let ability = battle.actors()[i].enemy_ability().cloned().unwrap();
            raise(battle.actor_mut(i), ability.config::<Params>().unwrap());
        });
        Some(seconds)
    }),
    // Each attack adds its stack on the hit frame before the damage, so the hit that earns a stack already benefits
    // from it. An attack cut off in its wind-up adds nothing.
    prepare_strike: Some(|battle, i, ability, targets, _| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        if targets.is_empty() {
            return;
        }
        let actor = battle.actor_mut(i);
        let mut charge = actor
            .buffs()
            .iter()
            .find(|buff| buff.key == CHARGE)
            .cloned()
            .unwrap_or_else(|| {
                let mut buff = Buff::new(CHARGE, json!({"atkPct":params.atk_per_stack}));
                buff.persist = true;
                buff.stacks = 0;
                buff
            });
        charge.stacks = (charge.stacks + 1).min(MAX_STACKS);
        actor.put(charge);
    }),
    ..Hooks::EMPTY
};
