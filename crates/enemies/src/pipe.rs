// The pipe and string leaders and their gold and dark echoes.
use super::echo::{self, Form};
use super::helpers::{area_allies, aspd_floor, elem, missile, most_hated};
use super::*;
use simcore_engine::engine::{EnemyShotTarget, Payload};
use simcore_model::{clip::playback_scale, projectile_flight::flight};

// Both of the pipe's attacks fire three shots 0.25 s apart, counted from the first attack event of the
// clip. The string fires a single shot at its attack event.
const SPELL_GAP: f64 = 0.25;

/// The shot of either form's attack and skill chases `target` and acts where it arrives; a target lost on the way
/// still leaves the shot its last position.
fn shoot(
    b: &mut Battle,
    i: usize,
    target: usize,
    form: Form,
    on_hit: impl Fn(&mut Battle, Payload, Option<usize>, f64, f64) + 'static,
) {
    let projectile = match form {
        Form::Gold => "projectile_enemy_acdumm",
        Form::Dark => "projectile_enemy_acduml",
    };
    let bolt = b.payload(i);
    b.enemy_projectile(i, EnemyShotTarget::Homing(target), flight(projectile).speed, true, move |b, hit, x, y| {
        on_hit(b, bolt, hit, x, y);
    });
}

#[derive(Clone, Debug)]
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
    acc: Beat,
    attack: f64,
    held_until: f64,
    poll: Beat,
    low: Option<bool>,
    evading: bool,
    sp: f64,
    left: f64,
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

/// The collider of the shots both forms throw.
fn shot_radius(form: Form) -> f64 {
    match form {
        Form::Gold => 1.6,
        Form::Dark => 1.8,
    }
}

// The attack clip's duration and strike. The pipe's 3.333333 s clip fires at 0.833333, the string's 1.833333 s
// clip at 0.5. A faster attack shortens the clip, and only a slowdown stretches it.
fn attack_clip(form: Form) -> (f64, f64) {
    match form {
        Form::Gold => (55. / 30., 0.5),
        Form::Dark => (100. / 30., 25. / 30.),
    }
}

// Normal attack: each shot is scheduled at its own time and lost if the cast is interrupted.
fn normal_attack(b: &mut Battle, i: usize, target: usize, form: Form, echo_target: bool) {
    let strikes = match form {
        Form::Gold => 1,
        Form::Dark => 3,
    };
    let now = b.time();
    let attack = b.begin_enemy_attack(i, DamageType::Arts);
    let (clip, event) = attack_clip(form);
    // Of the four attacks only the string's at an operator is not stretched by a slowdown.
    let a = &b.actors()[i];
    let slow = if form == Form::Gold && !echo_target { 1. } else { a.slow_down() };
    let scale = playback_scale(clip, None, Some(1.), a.interval(), slow);
    for strike in 0..strikes {
        let delay = (event + f64::from(strike) * SPELL_GAP) * scale;
        b.after_effect(delay, false, move |b| {
            if !b.actors()[i].is_alive() || !b.actors()[target].is_alive() {
                return;
            }
            if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), now) {
                return;
            }
            shoot(b, i, target, form, move |b, bolt, reached, x, y| {
                let area: Vec<_> = area_allies(b, bolt.source(b), x, y, shot_radius(form)).collect();
                let primary = reached.filter(|&j| !echo_target && !b.actors()[j].is_hidden());
                let targets = primary
                    .into_iter()
                    .chain(area.into_iter().filter(|&j| Some(j) != primary))
                    .chain(reached.filter(|_| echo_target));
                for j in targets {
                    let event = attack.bind(bolt.hit(b, DamageType::Arts, bolt.attack(b), DamagePath::Ranged, AttackType::Normal));
                    b.deal_damage(j, event);
                }
            });
        });
    }
}

// Primary Arts and element, then one independent gauge hit around each primary target. The first shot leaves
// 1.533333 s into a 4.167 s clip; the other two follow SPELL_GAP apart. The rest are lost if the pipe cannot
// finish the cast.
const SKILL_EVENTS: [f64; 3] = [46. / 30., 46. / 30. + SPELL_GAP, 46. / 30. + 2. * SPELL_GAP];

/// The string's skill shot leaves 2.033333 s into its clip.
const STRING_SKILL_EVENT: f64 = 61. / 30.;

fn skill_cast(form: Form) -> Cast {
    match form {
        Form::Gold => Cast::AttackSpeed { clip: 100. / 30., max_scale: Some(1.) },
        Form::Dark => Cast::Clip(125. / 30.),
    }
}

fn pipe_skill(b: &mut Battle, i: usize, echo: usize, splash: f64, ratio: f64) {
    let started = b.time();
    for event in SKILL_EVENTS {
        let at = skill_cast(Form::Dark).at(&b.actors()[i], event);
        b.after_effect(at, false, move |b| {
            if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), started) {
                return;
            }
            if !b.actors()[echo].is_alive() {
                return;
            }
            shoot(b, i, echo, Form::Dark, move |b, bolt, reached, x, y| pipe_burst(b, bolt, reached, (x, y), splash, ratio));
        });
    }
}

fn note(b: &mut Battle, bolt: Payload, target: usize, ratio: f64) {
    missile(b, bolt, target, 1., DamageType::Arts);
    if let Some(i) = bolt.source(b) {
        elem(b, i, target, b.actors()[i].attack() * ratio, "apoptosis");
    }
}

fn pipe_burst(b: &mut Battle, bolt: Payload, echo: Option<usize>, (x, y): (f64, f64), splash: f64, ratio: f64) {
    let targets: Vec<_> = area_allies(b, bolt.source(b), x, y, shot_radius(Form::Dark)).collect();
    for &target in &targets {
        note(b, bolt, target, ratio);
    }
    for target in targets.into_iter().chain(echo) {
        let Some(i) = bolt.source(b) else { break };
        let (x, y) = b.actors()[target].position();
        for j in 0..b.actors().len() {
            let a = &b.actors()[j];
            if a.is_default_ally()
                && a.is_alive()
                && !a.is_hidden()
                // The circle checks each enemy's centre.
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
    if let Some(echo) = echo {
        missile(b, bolt, echo, 1., DamageType::Arts);
    }
}

// One area strike around the echo, which then turns dark.
fn string_skill(b: &mut Battle, i: usize, echo: usize, ratio: f64) {
    let started = b.time();
    let at = skill_cast(Form::Gold).at(&b.actors()[i], STRING_SKILL_EVENT);
    b.after_effect(at, false, move |b| {
        if !super::helpers::attack_event_pending(&b.actors()[i], b.time(), started) || !b.actors()[echo].is_alive() {
            return;
        }
        shoot(b, i, echo, Form::Gold, move |b, bolt, reached, x, y| {
            let targets: Vec<_> = area_allies(b, bolt.source(b), x, y, shot_radius(Form::Gold)).collect();
            for target in targets {
                note(b, bolt, target, ratio);
            }
            if let Some(echo) = reached {
                echo::set_echo_form(b.actor_mut(echo), Form::Dark);
                missile(b, bolt, echo, 1., DamageType::Arts);
            }
        });
    });
}

fn tick(b: &mut Battle, i: usize, p: &Params) {
    let dt = b.dt();
    let now = b.time();
    let a = b.actor_mut(i);
    let low = a.effective_hp_ratio() < p.threshold;
    let can_cast = super::helpers::observe_attack_state(a, now);
    let silenced = a.flag(Flag::Silence);
    let Some(state) = a.content_mut().get_mut::<Pipe>() else {
        return;
    };
    state.sp = p.max_sp.min(state.sp + dt * p.increment);
    let changed = state.poll.advance(dt, Cadence::delayed(0.5)) && state.low != Some(low);
    if changed {
        state.low = Some(low);
        state.acc.reset();
    }
    let summon_ready = !changed && state.low.is_some_and(|band| {
        state.acc.advance(dt, Cadence::delayed(if band { p.low } else { p.high }))
    });
    let evade = low && p.dodge > 0.;
    if state.evading != evade {
        state.evading = evade;
        if evade {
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
    let interval = a.free_attack_spacing(a.content().get::<Pipe>().map_or(0., |s| s.attack) + dt);
    let clip = skill_cast(p.form).seconds(a);
    let Some(state) = a.content_mut().get_mut::<Pipe>() else {
        return;
    };
    if can_cast {
        state.attack += dt;
    }
    if can_cast && state.attack + 1e-9 >= interval && now >= state.held_until {
        let echoes = echoes_of(b, p.form);
        let target = if echoes.is_empty() {
            most_hated(b, i).first().copied()
        } else {
            echoes.iter().copied().reduce(|best, j| if b.enemy_hatred(j) > b.enemy_hatred(best) + 0.1 { j } else { best })
        };
        if let Some(target) = target {
            let Some(state) = b.actor_mut(i).content_mut().get_mut::<Pipe>() else {
                return;
            };
            state.attack = 0.;
            if !(p.form == Form::Dark && silenced) && !echoes.is_empty() && state.left <= 1e-9 && state.sp >= p.cost - 1e-6 {
                state.held_until = now + clip;
                state.sp = (state.sp - p.cost).max(0.);
                state.left = (p.cooldown + clip).max(CLIP_FRAME);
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
        state.left -= dt;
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
            acc: Beat::default(),
            attack: f64::INFINITY,
            held_until: 0.,
            poll: Beat::default(),
            low: None,
            evading: false,
            sp: p.initial_sp,
            left: p.initial,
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
