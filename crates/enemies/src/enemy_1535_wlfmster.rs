use super::*;
use simcore_engine::engine::BuffTicker;

const CAGE: &str = "ab:fearCage";
const AWE_RADIUS: f64 = 1.5; // radius of Ancient Awe
const AWE_ASPD: f64 = -50.;
const AWE_INTERVAL: f64 = 0.1; // seconds between aura refreshes
const REBORN_RANGE: f64 = 1.25; // attack range of the second form
/// WildCalling, a second-form skill: first ready after 5 s, then every 40 s. The cast lasts 5.5 s and is not
/// stretched by slowdown.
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
        skill: input.skill("FearCage").clone(),
        guard: 1. - input.talent_or("Passive.damage_resistance", 0.),
        rebirth: input.talent_or("Reborn.duration", 0.),
        ward: input.talent_or("Passive2.invincible_time", 0.),
        attack: input.talent_or("Passive2.atk", 0.),
        attack_time: input.talent_or("Passive2.base_attack_time", 0.),
    }
}

// FearCage uses its SP cost, when nonzero, as both its initial and its recurring cooldown in seconds.
fn cage_cooldown(skill: &Value, field: &str) -> f64 {
    let cost = num(skill, "spCost", 0.);
    if cost == 0. {
        num(skill, field, 0.)
    } else {
        cost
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
    elapsed: f64,
    cooldown: f64,
    caught: usize,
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

impl Wolf {
    fn update_caught(&mut self, caught: usize, bb: &Value, now: f64) {
        if caught < self.caught {
            self.cooldown -= num(bb, "sp", 0.) * (self.caught - caught) as f64;
            if caught == 0 {
                self.wait_until = now + num(bb, "duration_wait", 0.);
            }
        }
        self.caught = caught;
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
        || wolf.caught == 0
        || hp >= wolf.release_below - 1e-9
    {
        return;
    }
    wolf.update_caught(0, &p.skill["bb"], now);
    for ally in b.actors_mut() {
        if cage(ally).is_some_and(|f| f.source == source) {
            ally.remove(CAGE);
        }
    }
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
        battle.actor_mut(target).remove(CAGE);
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
    let (x, y) = wolf.position();
    let all = 0..battle.actors().len();
    battle.lease_strongest(
        all,
        "ab:ancientAwe",
        source,
        AWE_ASPD,
        |b, j| {
            let a = &b.actors()[j];
            up && a.overlaps_circle(x, y, AWE_RADIUS) && a.is_ally_aura_target()
        },
        |_, _| json!({"aspd": AWE_ASPD}),
    );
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
            elapsed: 0.,
            cooldown: cage_cooldown(&p.skill, "initCooldown"),
            caught: 0,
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
    // Second-form attacks deal an extra hit that can be dodged and does not count as an attack.
    dealt: Some(|battle, source, target, _, damage, _| {
        let actor = &battle.actors()[source];
        if actor
            .content()
            .get::<Wolf>()
            .is_some_and(|w| matches!(w.form, Form::Second))
        {
            helpers::double_hit(battle, source, target, damage.kind, 0.);
        }
    }),
    // The first knock-out removes the opening effects and starts the gradual rebirth.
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
        for ally in battle
            .actors_mut()
            .iter_mut()
            .filter(|a| a.is_alive() && !a.is_enemy() && !a.is_device())
        {
            ally.remove(CAGE);
        }
        let ticker = BuffTicker {
            interval: 0.,
            acc: 0.,
            data: p.rebirth,
            tick: during_rebirth,
        };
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
        let now = battle.time();
        let actor = battle.actor_mut(source);
        // WildCalling's timer runs in the second form only.
        if actor.content().get::<Wolf>().is_some_and(|w| matches!(w.form, Form::Second)) {
            tick_skill(actor, WILD_CALLING, WILD_CALLING_INITIAL);
        }
        let Some(wolf) = actor.content_mut().get_mut::<Wolf>() else {
            return;
        };
        wolf.elapsed += dt;
        if wolf.elapsed < AWE_INTERVAL - 1e-9 {
            wolf.cooldown -= dt;
            return;
        }
        wolf.elapsed -= AWE_INTERVAL;
        match wolf.form {
            Form::Second | Form::Rebirth(_) => return,
            Form::Opening => {}
        }
        let caught = battle
            .actors()
            .iter()
            .filter(|ally| cage(ally).is_some_and(|f| f.source == source))
            .count();
        let Some(wolf) = battle.actor_mut(source).content_mut().get_mut::<Wolf>() else {
            return;
        };
        wolf.update_caught(caught, &p.skill["bb"], now);
        if caught > 0 || now < wolf.wait_until {
            wolf.cooldown += AWE_INTERVAL;
        }
        wolf.cooldown -= dt;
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
            || wolf.cooldown > 1e-9
            || now < wolf.wait_until
            || !can_cast_skill(actor, now, "FearCage")
            || battle.actors().iter().any(|a| cage(a).is_some())
        {
            return None;
        }
        let mut targets: Vec<_> = (0..battle.actors().len())
            .filter(|&i| {
                battle.actors()[i].is_operator() && battle.enemy_can_target(source, i, true)
            })
            .collect();
        if targets.is_empty() {
            return None;
        }
        for remaining in (1..targets.len()).rev() {
            let choice = (battle.rng_draw() * (remaining + 1) as f64) as usize;
            targets.swap(remaining, choice);
        }
        let hp = battle.actor_mut(source).effective_hp_ratio();
        let wolf = battle.actor_mut(source).content_mut().get_mut::<Wolf>()?;
        wolf.cooldown = cage_cooldown(&p.skill, "cooldown").max(CLIP_FRAME);
        let bb = &p.skill["bb"];
        // The release threshold is set once, from the HP ratio at the cast, for the whole cast.
        wolf.release_below = hp + num(bb, "hp_ratio_offset", -0.2);
        targets.truncate(num(bb, "max_target", 3.) as usize);
        wolf.caught = targets.len();
        let fear = Fear {
            source,
            start: now,
            ramp: num(bb, "duration_bleed", 40.).max(1.),
            peak: num(bb, "hp_ratio", 0.),
        };
        for target in targets {
            let actor = battle.actor_mut(target);
            actor.content_mut().insert(fear);
            let mut buff = Buff::new(CAGE, json!({"aspd": num(bb, "attack_speed", 0.)}));
            buff.ticker = Some(BuffTicker {
                interval: 1.,
                acc: 0.,
                data: 0.,
                tick: cage_tick,
            });
            actor.put(buff);
        }
        Some(0.) // FearCage has no cast time
    }),
    ..Hooks::EMPTY
};
