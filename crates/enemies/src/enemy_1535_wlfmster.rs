use super::*;
use simcore_engine::engine::BuffTicker;

const CAGE: &str = "ab:fearCage";
const AWE_RADIUS: f64 = 1.5;
const AWE_ASPD: f64 = -50.;
const AWE_INTERVAL: f64 = 0.1;
const REBORN_RANGE: f64 = 1.25;

#[derive(Debug)]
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
    wait_until: f64,
}

#[derive(Clone, Copy, Debug)]
struct Fear {
    source: usize,
    start: f64,
    start_hp: f64,
    ramp: f64,
    peak: f64,
}

fn cage(actor: &Actor) -> Option<Fear> {
    if !actor.is_alive() || !actor.buffs().iter().any(|b| b.key == CAGE) {
        return None;
    }
    actor.content().get::<Fear>().copied()
}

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
    battle.lose_hp(target, hp * p.peak * progress, Some(p.source), &[]);
}

fn awe(battle: &mut Battle, source: usize) {
    let (x, y) = battle.actors()[source].position();
    for actor in battle
        .actors_mut()
        .iter_mut()
        .filter(|a| a.body_near(x, y, AWE_RADIUS) && a.is_ally_aura_target())
    {
        let mut buff = Buff::new("ab:ancientAwe", json!({"aspd": AWE_ASPD}));
        buff.left = 0.2 + 0.1;
        actor.put(buff);
    }
}

fn during_rebirth(battle: &mut Battle, source: usize, buff: &Buff) {
    let actor = &battle.actors()[source];
    let Some(Form::Rebirth(start)) = actor.content().get::<Wolf>().map(|wolf| wolf.form) else {
        return;
    };
    let Some(ticker) = buff.ticker else { return };
    let progress = (battle.time() - start) / ticker.data.max(DT);
    battle
        .actor_mut(source)
        .restore_enemy_rebirth_progress(progress);
    awe(battle, source);
}

fn finish_rebirth(actor: &mut Actor, params: &Params) {
    let Some(def) = actor.enemy_definition() else {
        return;
    };
    let (kind, base_interval) = (def.dmg_type, def.bat);
    actor.set_enemy_attack_form(kind, false);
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

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(source);
        actor.content_mut().insert(Wolf {
            form: Form::Opening,
            elapsed: 0.,
            cooldown: cage_cooldown(&p.skill, "initCooldown"),
            caught: 0,
            wait_until: f64::NEG_INFINITY,
        });
        let mut guard = Buff::new("ab:wolfGuard", json!({"dmgTakenMul": p.guard}));
        guard.persist = true;
        actor.put(guard);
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
    tick: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let now = battle.time();
        let Some(wolf) = battle.actor_mut(source).content_mut().get_mut::<Wolf>() else {
            return;
        };
        wolf.elapsed += DT;
        if wolf.elapsed < AWE_INTERVAL - 1e-9 {
            wolf.cooldown -= DT;
            return;
        }
        wolf.elapsed -= AWE_INTERVAL;
        match wolf.form {
            Form::Second => {
                awe(battle, source);
                return;
            }
            Form::Rebirth(_) => return,
            Form::Opening => {}
        }
        let hp = battle.actor_mut(source).effective_hp_ratio();
        let bb = &p.skill["bb"];
        let removal = num(bb, "hp_ratio_offset", 0.2).abs();
        let mut caught = 0;
        for ally in battle.actors_mut() {
            if let Some(p) = cage(ally).filter(|p| p.source == source) {
                if hp <= p.start_hp - removal + 1e-9 {
                    ally.remove(CAGE);
                } else {
                    caught += 1;
                }
            }
        }
        let Some(wolf) = battle.actor_mut(source).content_mut().get_mut::<Wolf>() else {
            return;
        };
        if caught < wolf.caught {
            wolf.cooldown -= num(bb, "sp", 0.) * (wolf.caught - caught) as f64;
            if caught == 0 {
                wolf.wait_until = now + num(bb, "duration_wait", 0.);
            }
        }
        if caught > 0 || now < wolf.wait_until {
            wolf.cooldown += AWE_INTERVAL;
        }
        wolf.cooldown -= DT;
        wolf.caught = caught;
    }),
    attack_turn: Some(|battle, source, ability, _| {
        let p = ability.config::<Params>()?;
        let actor = &battle.actors()[source];
        let wolf = actor.content().get::<Wolf>()?;
        let now = battle.time();
        if p.skill.is_null()
            || !matches!(wolf.form, Form::Opening)
            || wolf.cooldown > 1e-9
            || now < wolf.wait_until
            || !actor.can_cast_enemy_skill(now, false)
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
        wolf.cooldown = cage_cooldown(&p.skill, "cooldown").max(DT);
        let bb = &p.skill["bb"];
        let fear = Fear {
            source,
            start: now,
            start_hp: hp,
            ramp: num(bb, "duration_bleed", 40.).max(1.),
            peak: num(bb, "hp_ratio", 0.),
        };
        for target in targets.into_iter().take(num(bb, "max_target", 3.) as usize) {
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
        Some(0.)
    }),
    ..Hooks::EMPTY
};
