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
    cost: f64,
}

/// 合奏 is checked once a second against the echo's SP.
const SP_POLL: f64 = 1.;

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
        cost: num(skill, "spCost", f64::INFINITY),
    }
}

#[derive(Debug)]
struct Echo {
    form: Form,
    strikes: f64,
    sp: f64,
    poll: Beat,
    /// Pulses still to come: the attack at the blow, and whether the blow gives SP.
    pulses: VecDeque<(f64, bool)>,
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
    actor.switch_enemy_mode(form as usize);
}

// Pulses resolve in order, including the pulse earned on a lethal hit.
fn echo_hit(b: &mut Battle, enemy: usize, gives_sp: bool) {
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
    echo.pulses.push_back((attack, gives_sp));
    if echo.pulsing {
        return;
    }
    echo.pulsing = true;
    loop {
        let Some(echo) = b.actor_mut(enemy).content_mut().get_mut::<Echo>() else {
            return;
        };
        let Some((attack, gives_sp)) = echo.pulses.pop_front() else {
            echo.pulsing = false;
            return;
        };
        let (x, y) = b.actors()[enemy].position();
        let targets: Vec<_> = area_allies(b, enemy, x, y, 1.6).collect(); // 1.6: pulse radius
        for target in targets {
            hurt(b, Some(enemy), target, attack * p.pulse, DamageType::Arts, DamagePath::Melee, AttackType::Normal);
            elem(b, enemy, target, attack * p.element, "apoptosis");
        }
        let a = b.actor_mut(enemy);
        let alive = a.is_alive();
        let Some(echo) = a.content_mut().get_mut::<Echo>() else {
            return;
        };
        echo.strikes += 1.;
        echo.sp += f64::from(gives_sp);
        let (need, other) = match echo.form {
            Form::Gold => (p.gold.strikes, Form::Dark),
            Form::Dark => (p.dark.strikes, Form::Gold),
        };
        if alive && need > 0. && echo.strikes >= need {
            set_echo_form(a, other);
        }
    }
}

// 合奏: every living echo spends its SP, and those that can cast fire, in actor order.
fn ensemble(b: &mut Battle, p: Params) {
    let now = b.time();
    for i in 0..b.actors().len() {
        let a = b.actor_mut(i);
        if !a.is_alive() {
            continue;
        }
        let (x, y) = a.position();
        let castable = a.can_cast_enemy_skill(now, false);
        let Some(echo) = a.content_mut().get_mut::<Echo>() else {
            continue;
        };
        echo.sp = 0.;
        if !castable {
            continue;
        }
        let (radius, ratio) = match echo.form {
            Form::Gold => (0.8, p.gold.ensemble),
            Form::Dark => (1.6, p.dark.ensemble),
        }; // ensemble radius
        let targets: Vec<_> = area_allies(b, i, x, y, radius).collect();
        for target in targets {
            hurt(
                b, Some(i), target, b.actors()[i].attack(), DamageType::Arts,
                DamagePath::Melee,
                AttackType::Normal,
            );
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
            poll: Beat::default(),
            pulses: VecDeque::new(),
            pulsing: false,
        });
        set_echo_form(a, Form::Gold);
    }),
    // A blow counts whoever deals it: the pipe's and the string's own shots play the echo too.
    taken: Some(|b, i, _, hit, _| echo_hit(b, i, !hit.no_sp)),
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let dt = b.dt();
        let Some(&p) = ability.config::<Params>() else {
            return;
        };
        let a = b.actor_mut(i);
        let Some(echo) = a.content_mut().get_mut::<Echo>() else {
            return;
        };
        if echo.poll.advance(dt, Cadence::delayed(SP_POLL)) {
            if echo.sp >= p.cost {
                ensemble(b, p);
            }
        }
    }),
    ..Hooks::EMPTY
};
