use super::helpers::{area_allies, elem, hurt};
use super::*;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Gold,
    Dark,
}

#[derive(Clone, Copy, Debug)]
struct FormSpec {
    strikes: f64,
    speed: f64,
    attack: f64,
    ensemble: f64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    gold: FormSpec,
    dark: FormSpec,
    pulse: f64,
    element: f64,
    supply_exempt: bool,
    initial: f64,
    cooldown: f64,
    cost: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("Skill");
    Params {
        gold: FormSpec {
            strikes: input.talent_or("1.hit_times_to_switch", 0.),
            speed: input.talent_or("1.attack_speed", 0.),
            attack: 0.,
            ensemble: input.talent_or("4.ep_damage_ratio_passion", 0.),
        },
        dark: FormSpec {
            strikes: input.talent_or("2.hit_times_to_switch", 0.),
            speed: input.talent_or("2.move_speed", 0.),
            attack: input.talent_or("2.atk", 0.),
            ensemble: input.talent_or("4.ep_damage_ratio_depassion", 0.),
        },
        pulse: input.talent_or("3.atk_scale", 0.),
        element: input.talent_or("3.ep_damage_ratio", 0.),
        supply_exempt: input.record["supplyExempt"] == true,
        initial: num(skill, "initCooldown", f64::INFINITY),
        cooldown: num(skill, "cooldown", f64::INFINITY),
        cost: num(skill, "spCost", f64::INFINITY),
    }
}

#[derive(Debug)]
struct Echo {
    form: Form,
    strikes: f64,
    sp: f64,
    left: f64,
    pulses: VecDeque<f64>,
    pulsing: bool,
}

pub(super) fn form(actor: &Actor) -> Option<Form> {
    actor.content().get::<Echo>().map(|state| state.form)
}

pub(super) fn set_echo_form(actor: &mut Actor, form: Form) {
    let Some(&p) = actor
        .enemy_ability()
        .and_then(EnemyAbility::config::<Params>)
    else {
        return;
    };
    let Some(echo) = actor.content_mut().get_mut::<Echo>() else {
        return;
    };
    echo.form = form;
    echo.strikes = 0.;
    let mods = match form {
        Form::Gold => json!({"aspd": p.gold.speed}),
        Form::Dark => json!({"atkPct": p.dark.attack, "movePct": p.dark.speed}),
    };
    let mut buff = Buff::new("boss:echoForm", mods);
    buff.persist = true;
    actor.put(buff);
}

// Earned pulses resolve first in, first out, including the pulse earned by a lethal hit.
pub(super) fn echo_hit(b: &mut Battle, enemy: usize) {
    let a = b.actor_mut(enemy);
    if !a.is_alive() {
        return;
    }
    let attack = a.attack();
    let Some(&p) = a.enemy_ability().and_then(EnemyAbility::config::<Params>) else {
        return;
    };
    let Some(echo) = a.content_mut().get_mut::<Echo>() else {
        return;
    };
    echo.pulses.push_back(attack);
    if echo.pulsing {
        return;
    }
    echo.pulsing = true;
    loop {
        let Some(echo) = b.actor_mut(enemy).content_mut().get_mut::<Echo>() else {
            return;
        };
        let Some(attack) = echo.pulses.pop_front() else {
            echo.pulsing = false;
            return;
        };
        let (x, y) = b.actors()[enemy].position();
        let targets: Vec<_> = area_allies(b, enemy, x, y, 1.6).collect(); // 1.6: pulse radius
        for target in targets {
            hurt(b, Some(enemy), target, attack * p.pulse, DamageType::Arts);
            elem(b, enemy, target, attack * p.element, "apoptosis");
        }
        let a = b.actor_mut(enemy);
        let alive = a.is_alive();
        let Some(echo) = a.content_mut().get_mut::<Echo>() else {
            return;
        };
        echo.strikes += 1.;
        echo.sp += 1.;
        let (need, other) = match echo.form {
            Form::Gold => (p.gold.strikes, Form::Dark),
            Form::Dark => (p.dark.strikes, Form::Gold),
        };
        if alive && need > 0. && echo.strikes >= need {
            set_echo_form(a, other);
        }
    }
}

// 合奏: all living echoes fire in actor order.
fn ensemble(b: &mut Battle, p: Params) {
    for i in 0..b.actors().len() {
        let a = b.actor_mut(i);
        if !a.is_alive() {
            continue;
        }
        let (x, y) = a.position();
        let Some(echo) = a.content_mut().get_mut::<Echo>() else {
            continue;
        };
        echo.sp = 0.;
        let (radius, ratio) = match echo.form {
            Form::Gold => (0.8, p.gold.ensemble),
            Form::Dark => (1.6, p.dark.ensemble),
        }; // ensemble radius
        let targets: Vec<_> = area_allies(b, i, x, y, radius).collect();
        for target in targets {
            hurt(b, Some(i), target, b.actors()[i].attack(), DamageType::Arts);
            elem(b, i, target, b.actors()[i].attack() * ratio, "apoptosis");
        }
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| {
        let Some(&p) = ability.config::<Params>() else {
            return;
        };
        let a = b.actor_mut(i);
        super::helpers::set_token_hits(a, p.supply_exempt);
        a.content_mut().insert(Echo {
            form: Form::Gold,
            strikes: 0.,
            sp: 0.,
            left: p.initial,
            pulses: VecDeque::new(),
            pulsing: false,
        });
        set_echo_form(a, Form::Gold);
    }),
    taken: Some(|b, i, _, hit, _| {
        if hit
            .source
            .or(hit.credit)
            .is_some_and(|source| !b.actors()[source].is_enemy())
        {
            echo_hit(b, i);
        }
    }),
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let Some(&p) = ability.config::<Params>() else {
            return;
        };
        let now = b.time();
        let a = b.actor_mut(i);
        let can_cast = a.can_cast_enemy_skill(now, false);
        let Some(echo) = a.content_mut().get_mut::<Echo>() else {
            return;
        };
        echo.left -= DT;
        if echo.left <= 1e-9 && can_cast && echo.sp >= p.cost {
            echo.left = p.cooldown.max(DT);
            ensemble(b, p);
        }
    }),
    ..Hooks::EMPTY
};
