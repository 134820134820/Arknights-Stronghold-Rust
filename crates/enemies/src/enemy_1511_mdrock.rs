use super::*;

const POWER: &str = "ab:rockPower";
const CHARGE: &str = "ab:rockCharge";
const MAX_STACKS: usize = 6;

#[derive(Debug)]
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
        atk_per_stack: input.talent_or("charge.attack@enemy_mdrock_s_1[charge].atk", 0.)
            / MAX_STACKS as f64,
        refresh,
    }
}

#[derive(Debug)]
struct Refresh(f64);

fn raise(actor: &mut Actor, params: &Params) {
    let mut barrier = Buff::new(POWER, json!({"hpPct":params.hp, "aspd":params.aspd}));
    barrier.persist = true;
    barrier.set_absorption(params.amount);
    barrier.injury.shield_types = Some(&[DamageType::Arts]);
    barrier.injury.scripted_barrier = true;
    actor.put(barrier);
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(i);
        if params.amount > 0. {
            raise(actor, params);
        }
        if let Some((initial, _)) = params.refresh {
            actor.content_mut().insert(Refresh(initial));
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        let Some((_, cooldown)) = params.refresh else {
            return;
        };
        let now = battle.time();
        let actor = battle.actor_mut(i);
        let can_cast = actor.can_cast_enemy_skill(now, false);
        let Some(left) = actor.content_mut().get_mut::<Refresh>() else {
            return;
        };
        left.0 -= DT;
        if left.0 <= 1e-9 && can_cast {
            left.0 = cooldown.max(DT);
            raise(actor, params);
        }
    }),
    after_attack: Some(|battle, i, ability, _| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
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
