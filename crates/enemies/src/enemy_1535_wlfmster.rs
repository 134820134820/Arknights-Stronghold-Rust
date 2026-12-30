use super::*;

const CAGE: &str = "ab:fearCage";
const FEAR_CAGE: &str = "FearCage";
const CAGE_CAST: f64 = 5.;
const CAGE_ON_ATTACK: f64 = 4. + 11. / 30.;
const AWE_RADIUS: f64 = 1.5;
const AWE_ASPD: f64 = -50.;
const REBORN_RANGE: f64 = 1.25;
const WILD_CALLING: &str = "WildCalling";
const WILD_CALLING_COOLDOWN: f64 = 40.;
const WILD_CALLING_INITIAL: f64 = 5.;
const WILD_CALLING_CAST: f64 = 5.5;

#[derive(Clone, Debug)]
pub(super) struct Params {
    skill: Value,
    guard: f64,
    rebirth: f64,
    ward: f64,
    attack: f64,
    attack_time: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skill: input.skill(FEAR_CAGE).clone(),
        guard: 1. - input.talent_or("Passive.damage_resistance", 0.),
        rebirth: input.talent_or("Reborn.duration", 0.),
        ward: input.talent_or("Passive2.invincible_time", 0.),
        attack: input.talent_or("Passive2.atk", 0.),
        attack_time: input.talent_or("Passive2.base_attack_time", 0.),
    }
}

#[derive(Clone, Copy, Debug)]
enum Form {
    Opening,
    Rebirth(f64),
    Second,
}

#[derive(Debug)]
struct Wolf {
    form: Form,
    /// SP recovers 1 a second up to FearCage's `spCost`, cages or not, except while FearCage casts.
    sp: f64,
    captives: Vec<usize>,
    refund: f64,
    release_below: f64,
    wait_until: f64,
}

#[derive(Clone, Copy, Debug)]
struct Fear {
    source: usize,
    start: f64,
    ramp: f64,
    peak: f64,
}

fn finish_cage(b: &mut Battle, source: usize, target: usize) {
    let Some(wolf) = b.actor_mut(source).content_mut().get_mut::<Wolf>() else {
        return;
    };
    if let Some(index) = wolf.captives.iter().position(|&i| i == target) {
        wolf.captives.swap_remove(index);
        wolf.sp += wolf.refund;
        b.actor_mut(target).remove(CAGE);
    }
}

fn release_all(b: &mut Battle, source: usize) {
    while let Some(&target) = b.actors()[source].content().get::<Wolf>().and_then(|w| w.captives.last()) {
        finish_cage(b, source, target);
    }
}

// HP is checked only when damage or healing is applied to the enemy.
// The periodic check sees cages ending for other reasons, such as retreat.
fn check_cage_release(b: &mut Battle, source: usize, ability: &EnemyAbility) {
    let now = b.time();
    let a = b.actor_mut(source);
    let hp = a.effective_hp_ratio();
    let (Some(wolf), Some(p)) = (a.content_mut().get_mut::<Wolf>(), ability.config::<Params>()) else {
        return;
    };
    if !matches!(wolf.form, Form::Opening)
        || wolf.captives.is_empty()
        || hp >= wolf.release_below - 1e-9
    {
        return;
    }
    wolf.wait_until = now + num(&p.skill["bb"], "duration_wait", 0.);
    release_all(b, source);
}

fn cage_most_hated(battle: &mut Battle, source: usize, bb: &Value) {
    let mut targets = helpers::most_hated(battle, source);
    helpers::by_hatred_alone(battle, &mut targets);
    targets.truncate(num(bb, "max_target", 3.) as usize);
    let now = battle.time();
    let actor = battle.actor_mut(source);
    let hp = actor.effective_hp_ratio();
    let Some(wolf) = actor.content_mut().get_mut::<Wolf>() else {
        return;
    };
    // All cages from one cast share an HP threshold.
    wolf.release_below = hp + num(bb, "hp_ratio_offset", -0.2);
    let fear = Fear {
        source,
        start: now,
        ramp: num(bb, "duration_bleed", 40.).max(1.),
        peak: num(bb, "hp_ratio", 0.),
    };
    for &target in &targets {
        let actor = battle.actor_mut(target);
        actor.content_mut().insert(fear);
        let mut buff = Buff::new(CAGE, json!({"aspd": num(bb, "attack_speed", 0.)}));
        buff.ticker = Some(Cadence::delayed(1.).ticker(0., cage_tick));
        actor.put(buff);
    }
    battle.actor_mut(source).content_mut().get_mut::<Wolf>().unwrap().captives = targets;
}

fn cage(actor: &Actor) -> Option<Fear> {
    if !actor.is_alive() || !actor.buffs().iter().any(|b| b.key == CAGE) {
        return None;
    }
    actor.content().get::<Fear>().copied()
}

// The cage drains HP directly, without triggering on-hit effects.
fn cage_tick(battle: &mut Battle, target: usize, _: &Buff) {
    let Some(p) = cage(&battle.actors()[target]) else {
        return;
    };
    if !battle.actors()[p.source].is_alive() {
        finish_cage(battle, p.source, target);
        return;
    }
    let progress = ((battle.time() - p.start) / p.ramp).min(1.);
    let hp = battle.actor_mut(target).effective_max_hp();
    battle.apply_skipped_loss(target, hp * p.peak * progress, Some(p.source), &[]);
}

// Ancient Awe is an aura, so it also reaches airborne allies.
fn hold_awe(battle: &mut Battle, source: usize) {
    let wolf = &battle.actors()[source];
    let up = wolf.is_alive()
        && wolf
            .content()
            .get::<Wolf>()
            .is_some_and(|w| matches!(w.form, Form::Second | Form::Rebirth(_)));
    let awed = super::helpers::circle_aura(battle, source, "awe", up, AWE_RADIUS);
    battle.lease_on(&awed, "ab:ancientAwe", source, AWE_ASPD, || json!({"aspd": AWE_ASPD}));
}

// HP refills gradually during the rebirth, and the aura stays active.
fn during_rebirth(battle: &mut Battle, source: usize, buff: &Buff) {
    let actor = &battle.actors()[source];
    let Some(Form::Rebirth(start)) = actor.content().get::<Wolf>().map(|wolf| wolf.form) else {
        return;
    };
    let Some(ticker) = buff.ticker else { return };
    let progress = (battle.time() - start) / ticker.data.max(CLIP_FRAME);
    battle
        .actor_mut(source)
        .restore_enemy_rebirth_progress(progress);
}

// The second form attacks at range, with a different ATK and attack interval.
fn finish_rebirth(actor: &mut Actor, params: &Params) {
    let Some(def) = actor.enemy_definition() else {
        return;
    };
    let (kind, base_interval) = (def.dmg_type, def.bat);
    actor.set_enemy_attack_form(kind, false);
    actor.switch_enemy_mode(1); // the second form
    if let Some(wolf) = actor.content_mut().get_mut::<Wolf>() {
        wolf.form = Form::Second;
    }
    let mut rage = Buff::new(
        "ab:wolfRage",
        json!({
            "atkPct": params.attack,
            "batPct": params.attack_time / if base_interval == 0. { 1. } else { base_interval },
        }),
    );
    rage.persist = true;
    actor.put(rage);
    actor.finish_enemy_rebirth(1.);
    if params.ward > 0. {
        let mut ward = Buff::new("ab:reborn:inv", Value::Null);
        ward.left = params.ward;
        ward.flags = json!({"invulnerable": true});
        actor.put(ward);
    }
}

/// WildCalling takes the place of the main attack as soon as it is ready, with or without a target; silence
/// prevents it. The enemy stands for the 5.5 s of the cast, which has no other effect.
fn wild_calling(actor: &mut Actor, now: f64) -> Option<f64> {
    if !skill_ready(actor, WILD_CALLING) || !can_cast_skill(actor, now, WILD_CALLING) {
        return None;
    }
    let seconds = Cast::Specified(WILD_CALLING_CAST).seconds(actor);
    begin_skill(actor, WILD_CALLING, WILD_CALLING_COOLDOWN, seconds);
    Some(seconds)
}

pub(super) const HOOKS: Hooks = Hooks {
    // The first form starts with damage reduction and stun immunity.
    spawn: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        battle.hold_aura(source, move |b| hold_awe(b, source));
        let actor = battle.actor_mut(source);
        actor.content_mut().insert(Wolf {
            form: Form::Opening,
            sp: 0.,
            captives: vec![],
            refund: num(&p.skill["bb"], "sp", 0.),
            release_below: 0.,
            wait_until: f64::NEG_INFINITY,
        });
        // First form: reduces physical and Arts damage taken.
        let mut guard = Buff::new(
            "ab:wolfGuard",
            json!({"physTakenMul": p.guard, "artsTakenMul": p.guard}),
        );
        guard.persist = true;
        actor.put(guard);
        install_modifier_check(battle, source, ability, check_cage_release);
        battle.hooks_mut().on_death_context.on_owned(source, 0, false, |b, target, _, _, _| {
            let source = b.hook_owner().unwrap();
            if source == target {
                release_all(b, source);
            } else {
                finish_cage(b, source, target);
            }
        });
        install_status_rejection(battle, source, 50, |actor, status| {
            status == Status::Stun
                && actor
                    .content()
                    .get::<Wolf>()
                    .is_some_and(|wolf| matches!(wolf.form, Form::Opening))
        });
    }),
    attack_profile: Some(|actor, _| EnemyAttackProfile {
        radius: actor
            .content()
            .get::<Wolf>()
            .filter(|w| matches!(w.form, Form::Second))
            .map(|_| {
                actor
                    .enemy_definition()
                    .map_or(REBORN_RANGE, |def| def.range_radius.max(REBORN_RANGE))
            }),
        ..Default::default()
    }),
    prevent_death: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return false;
        };
        let now = battle.time();
        let actor = battle.actor_mut(source);
        let Some(wolf) = actor.content_mut().get_mut::<Wolf>() else {
            return false;
        };
        if !matches!(wolf.form, Form::Opening) {
            return false;
        }
        wolf.form = Form::Rebirth(now);
        actor.remove("ab:wolfGuard");
        release_all(battle, source);
        let ticker = Cadence::delayed(battle.dt()).ticker(p.rebirth, during_rebirth);
        start_rebirth(battle, source, p.rebirth, Some(ticker));
        if p.rebirth <= 0. {
            finish_rebirth(battle.actor_mut(source), p);
        }
        true
    }),
    buff_expired: Some(|battle, source, ability, key| {
        if key == "ab:reborn"
            && battle.actors()[source].is_alive()
            && let Some(p) = ability.config::<Params>()
        {
            finish_rebirth(battle.actor_mut(source), p);
        }
    }),
    tick_hidden: true,
    // The FearCage cooldown pauses while an operator is caged; SP is refunded as each cage ends.
    tick: Some(|battle, source, ability| {
        let dt = battle.dt();
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(source);
        // WildCalling's timer runs in the second form only.
        if actor.content().get::<Wolf>().is_some_and(|w| matches!(w.form, Form::Second)) {
            tick_skill(actor, WILD_CALLING, WILD_CALLING_INITIAL);
        }
        tick_skill(actor, FEAR_CAGE, 0.);
        let recovers = !skill_casting(actor, FEAR_CAGE);
        let Some(wolf) = actor.content_mut().get_mut::<Wolf>() else {
            return;
        };
        if recovers {
            wolf.sp = (wolf.sp + dt).min(num(&p.skill, "spCost", 0.));
        }
    }),
    // FearCage picks its victims at random among all eligible operators.
    attack_turn: Some(|battle, source, ability, _| {
        let p = ability.config::<Params>()?;
        let actor = &battle.actors()[source];
        let wolf = actor.content().get::<Wolf>()?;
        let now = battle.time();
        if matches!(wolf.form, Form::Second) {
            return wild_calling(battle.actor_mut(source), now);
        }
        if p.skill.is_null()
            || !matches!(wolf.form, Form::Opening)
            || wolf.sp < num(&p.skill, "spCost", 0.) - 1e-9
            || now < wolf.wait_until
            || !skill_ready(actor, FEAR_CAGE)
            || !can_cast_skill(actor, now, FEAR_CAGE)
            || battle.actors().iter().any(|a| cage(a).is_some())
        {
            return None;
        }
        if helpers::most_hated(battle, source).is_empty() {
            return None;
        }
        let actor = battle.actor_mut(source);
        actor.content_mut().get_mut::<Wolf>()?.sp -= num(&p.skill, "spCost", 0.);
        begin_skill(actor, FEAR_CAGE, 0., CAGE_CAST);
        let bb = p.skill["bb"].clone();
        let on_attack = event_delay(actor.frame(), CAGE_ON_ATTACK, 1.);
        on_skill_event(battle, source, FEAR_CAGE, on_attack, move |b| cage_most_hated(b, source, &bb));
        Some(CAGE_CAST)
    }),
    ..Hooks::EMPTY
};
