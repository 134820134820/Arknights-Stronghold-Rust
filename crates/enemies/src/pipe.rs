// The pipe and string leaders and their gold and dark echoes.
use super::echo::{self, Form};
use super::helpers::{area_allies, aspd_floor, elem, fair_order, hurt};
use super::*;

// Both of the pipe's attacks fire three shots 0.25 s apart, counted from the first attack event of the
// clip. The string fires a single shot at its attack event.
const SPELL_GAP: f64 = 0.25;

#[derive(Debug)]
pub(super) struct Params {
    form: Form,
    echo: String,
    high: f64,
    low: f64,
    threshold: f64,
    dodge: f64,
    raw_zero_aspd: bool,
    initial: f64,
    cooldown: f64,
    clip: f64,
    cost: f64,
    splash: f64,
    element: f64,
    initial_sp: f64,
    max_sp: f64,
    increment: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let string = input.record["string"] == true;
    let skill = input.skill("1");
    let high = num(input.record, "high", 40.);
    let sp = &input.record["sp"];
    Params {
        form: if string { Form::Gold } else { Form::Dark },
        echo: input.record["echo"].as_str().unwrap_or_default().into(),
        high,
        low: num(input.record, "low", high),
        threshold: input.talent_or("1.hp_ratio", 0.),
        dodge: input.talent_or("1.prob", 0.),
        raw_zero_aspd: input.record["rawAspd"].as_f64() == Some(0.),
        initial: num(skill, "initCooldown", f64::INFINITY),
        cooldown: num(skill, "cooldown", f64::INFINITY),
        clip: if string { 100. / 30. } else { 125. / 30. },
        cost: num(skill, "spCost", f64::INFINITY),
        splash: num(&skill["bb"], "range_radius", 0.),
        element: num(&skill["bb"], "ep_damage_ratio", 0.),
        initial_sp: num(sp, "initSp", 0.),
        max_sp: num(sp, "maxSp", f64::INFINITY),
        increment: num(sp, "increment", 1.),
    }
}

#[derive(Debug)]
struct Pipe {
    acc: f64,
    attack: f64,
    held_until: f64,
    low: bool,
    sp: f64,
    left: f64,
    turn: usize,
}

fn echoes_of(b: &Battle, form: Form) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| (a.is_alive() && echo::form(a) == Some(form)).then_some(i))
        .collect()
}

// Spawns the echoes on their branch route, or on an ordinary route to the nearest goal if there is
// none.
fn summon(b: &mut Battle, i: usize, p: &Params) {
    let mods = b.boss_summon_mods_for(i, 1.);
    let echoes = b
        .spawn_boss_branch("summon_enemy", 0, &mods)
        .unwrap_or_else(|| {
            let position = b.actors()[i].position();
            let tile = b.actors()[i].tile();
            let goal = b.nearest_boss_goal(tile).unwrap_or(tile);
            b.spawn_boss_enemy(
                json!({"enemyKey":p.echo,"mods":mods,"route":{"start":tile,"end":goal}}),
                Some(position),
            )
            .into_iter()
            .collect()
        });
    for target in echoes {
        echo::set_echo_form(b.actor_mut(target), p.form);
    }
}

// Attack clip length and the time of its first attack event. A faster attack shortens the clip,
// a slower one never stretches it.
fn attack_clip(form: Form) -> (f64, f64) {
    match form {
        Form::Gold => (1.833333, 0.5),
        Form::Dark => (3.333333, 0.833333),
    }
}

// Normal attack: each shot is scheduled at its own time and lost if the cast is interrupted.
fn normal_attack(b: &mut Battle, i: usize, target: usize, form: Form, echo_target: bool) {
    let (strikes, radius) = match form {
        Form::Gold => (1, 3.),
        Form::Dark => (3, 1.8),
    }; // Shots per attack and hit radius.
    let now = b.time();
    b.actor_mut(i).record_attack(now);
    let (clip, event) = attack_clip(form);
    let scale = (b.actors()[i].interval() / clip).clamp(0.1, 1.);
    for strike in 0..strikes {
        let delay = (event + f64::from(strike) * SPELL_GAP) * scale;
        b.after_effect(delay, false, move |b| {
            if !b.actors()[i].is_alive() || !b.actors()[target].is_alive() {
                return;
            }
            if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), now) {
                return;
            }
            let (x, y) = b.actors()[target].position();
            let area: Vec<_> = area_allies(b, i, x, y, radius).collect();
            let primary = (!echo_target && !b.actors()[target].is_hidden()).then_some(target);
            let targets = primary
                .into_iter()
                .chain(area.into_iter().filter(|&j| Some(j) != primary));
            for j in targets {
                let mut event = DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].attack());
                event.is_attack = true;
                b.deal_damage(j, event);
            }
            if echo_target {
                echo::echo_hit(b, target);
            }
        });
    }
}

// The pipe's skill: arts damage and element on each primary target, then one independent gauge hit
// around it. The first shot leaves 1.533333 s into the cast and the other two follow SPELL_GAP apart.
// Shots still to come are lost if the pipe cannot finish the cast. The projectile's flight time is not
// modelled.
const SKILL_EVENTS: [f64; 3] = [1.533333, 1.533333 + SPELL_GAP, 1.533333 + 2. * SPELL_GAP];

fn pipe_skill(b: &mut Battle, i: usize, echo: usize, splash: f64, ratio: f64) {
    let started = b.time();
    for at in SKILL_EVENTS {
        b.after_effect(at, false, move |b| {
            if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), started) {
                return;
            }
            if !b.actors()[echo].is_alive() {
                return;
            }
            let (x, y) = b.actors()[echo].position();
            let targets: Vec<_> = area_allies(b, i, x, y, 1.8).collect(); // Pipe attack.
            for &target in &targets {
                hurt(b, Some(i), target, b.actors()[i].attack(), DamageType::Arts);
                elem(b, i, target, b.actors()[i].attack() * ratio, "apoptosis");
            }
            for target in targets {
                let (x, y) = b.actors()[target].position();
                for j in 0..b.actors().len() {
                    let a = &b.actors()[j];
                    if !a.is_enemy()
                        && a.is_alive()
                        && !a.is_device()
                        && !a.is_hidden()
                        // The splash tests target centres, unlike the projectile that picked the primary targets.
                        && a.centre_in_circle(x, y, splash)
                    {
                        super::helpers::elem_ignoring_select(
                            b,
                            i,
                            j,
                            b.actors()[i].attack() * ratio,
                            "apoptosis",
                        );
                    }
                }
            }
            echo::echo_hit(b, echo);
        });
    }
}

// One area strike around the echo, which then turns dark.
fn string_skill(b: &mut Battle, i: usize, echo: usize, ratio: f64) {
    let (x, y) = b.actors()[echo].position();
    let targets: Vec<_> = area_allies(b, i, x, y, 3.).collect(); // String attack.
    for target in targets {
        hurt(b, Some(i), target, b.actors()[i].attack(), DamageType::Arts);
        elem(b, i, target, b.actors()[i].attack() * ratio, "apoptosis");
    }
    echo::set_echo_form(b.actor_mut(echo), Form::Dark);
}

fn tick(b: &mut Battle, i: usize, p: &Params) {
    let now = b.time();
    let a = b.actor_mut(i);
    let low = a.effective_hp_ratio() < p.threshold;
    let can_cast = super::helpers::observe_attack_state(a, now);
    let silenced = a.flag(Flag::Silence);
    let Some(state) = a.content_mut().get_mut::<Pipe>() else {
        return;
    };
    state.sp = p.max_sp.min(state.sp + DT * p.increment);
    let changed = state.low != low;
    if changed {
        state.low = low;
        state.acc = 0.;
    }
    state.acc += DT;
    let summon_ready = state.acc >= if low { p.low } else { p.high };
    if summon_ready {
        state.acc = 0.;
    }
    if changed {
        if low && p.dodge > 0. {
            let mut buff = Buff::new(
                "boss:pipeEvade",
                json!({"dodgePhys":p.dodge,"dodgeArts":p.dodge}),
            );
            buff.persist = true;
            a.put(buff);
        } else {
            a.remove("boss:pipeEvade");
        }
    }
    if summon_ready {
        summon(b, i, p);
    }

    let a = b.actor_mut(i);
    let interval = a.attack_period();
    let Some(state) = a.content_mut().get_mut::<Pipe>() else {
        return;
    };
    if can_cast {
        state.attack += DT;
    }
    if can_cast && state.attack + 1e-9 >= interval && now >= state.held_until {
        let mut turn = state.turn;
        let echoes = echoes_of(b, p.form);
        let target = if echoes.is_empty() {
            fair_order(b, i, &mut turn).first().copied()
        } else {
            Some(echoes[(b.rng_draw() * echoes.len() as f64) as usize])
        };
        if let Some(target) = target {
            let Some(state) = b.actor_mut(i).content_mut().get_mut::<Pipe>() else {
                return;
            };
            state.attack = 0.;
            state.turn = turn;
            if !(p.form == Form::Dark && silenced) && !echoes.is_empty() && state.left <= 1e-9 && state.sp >= p.cost - 1e-6 {
                state.held_until = now + p.clip;
                state.sp = (state.sp - p.cost).max(0.);
                state.left = (p.cooldown + p.clip).max(DT);
                for echo in echoes {
                    match p.form {
                        Form::Dark => pipe_skill(b, i, echo, p.splash, p.element),
                        Form::Gold => string_skill(b, i, echo, p.element),
                    }
                }
            } else {
                normal_attack(b, i, target, p.form, !echoes.is_empty());
            }
        }
    }
    if let Some(state) = b.actor_mut(i).content_mut().get_mut::<Pipe>() {
        state.left -= DT;
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let a = b.actor_mut(i);
        if p.form == Form::Dark {
            super::helpers::bound_leader(a);
        }
        aspd_floor(a, p.raw_zero_aspd, 0.);
        a.content_mut().insert(Pipe {
            acc: 0.,
            attack: f64::INFINITY,
            held_until: 0.,
            low: false,
            sp: p.initial_sp,
            left: p.initial,
            turn: 0,
        });
        if p.form == Form::Gold {
            let mut buff = Buff::new("boss:eternal", Value::Null);
            buff.persist = true;
            buff.flags = json!({"invulnerable":true,"untargetable":true});
            a.put(buff);
        }
    }),
    tick_hidden: true,
    attack_profile: Some(|_, _| EnemyAttackProfile {
        suppress: true,
        ..Default::default()
    }),
    death: Some(|b, i, ability, _| {
        if ability
            .config::<Params>()
            .is_some_and(|p| p.form == Form::Dark)
        {
            for j in 0..b.actors().len() {
                if j != i
                    && b.actors()[j].is_alive()
                    && b.actors()[j]
                        .enemy_ability()
                        .and_then(EnemyAbility::config::<Params>)
                        .is_some_and(|p| p.form == Form::Gold)
                {
                    b.kill_wave_actor(j, None);
                }
            }
        }
    }),
    tick: Some(|b, i, ability| {
        if let Some(p) = ability.config::<Params>() {
            tick(b, i, p);
        }
    }),
    ..Hooks::EMPTY
};
