use super::*;

#[derive(Clone, Debug)]
pub(super) struct Veil {
    count: usize,
    initial: f64,
    cooldown: f64,
    duration: f64,
    radius: f64,
    has_skill: bool,
}

pub(super) fn read(input: AbilityInput<'_>) -> Veil {
    let skill = input.skill("InvisibleShield");
    Veil {
        count: input.talent_or("DeadSpawn.cnt", 0.).ceil().clamp(0., 8.) as usize,
        initial: num(skill, "initCooldown", 0.),
        cooldown: num(skill, "cooldown", 0.),
        duration: input.talent_or(
            "InvisibleShield.duration",
            num(&skill["bb"], "duration", 0.),
        ),
        radius: num(input.record, "radius", 2.),
        has_skill: !skill.is_null(),
    }
}

#[derive(Debug)]
struct VeiledUntil(f64);

fn veil_area(battle: &mut Battle, source: usize, radius: Option<f64>) {
    const KEY: &str = "ab:veiled";
    let (x, y) = battle.actors()[source].position();
    enemy_stat_aura::lease_on_contact(
        battle,
        source,
        KEY,
        None,
        |b, j| {
            let a = &b.actors()[j];
            j != source && a.is_enemy() && a.is_alive() && !a.is_hidden()
                && radius.is_some_and(|r| a.overlaps_circle(x, y, r))
        },
        |_, _| true,
        || {
            let mut buff = Buff::new(KEY, Value::Null);
            buff.flags = json!({"stealth": true});
            buff.stealth_restore = 0.;
            buff
        },
    );
}

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    tick_hidden: true,
    // The veil ends when its source reaches the gate.
    spawn: Some(|b, source, _| {
        b.hooks_mut().on_death_context.on_owned(source, 40, false, |b, j, reason, _, _| {
            if b.hook_owner() == Some(j) && reason == DeathReason::Leak {
                veil_area(b, j, None);
            }
        });
    }),
    // InvisibleShield needs no target.
    attack_turn: Some(|battle, source, ability, _| {
        let veil = ability.config::<Veil>().unwrap();
        let actor = &battle.actors()[source];
        if !veil.has_skill
            || !skill_turn::ready(actor, "InvisibleShield", veil.initial)
            || !can_cast_skill(actor, battle.time(), "InvisibleShield")
        {
            return None;
        }
        // The cast lasts 1.4 s and the veil rises 0.7 s in.
        let cast = Cast::Clip(1.4);
        let actor = battle.actor_mut(source);
        let seconds = cast.seconds(actor);
        begin_skill(actor, "InvisibleShield", veil.cooldown, seconds);
        let (at, duration) = (cast.at(actor, 0.7), veil.duration);
        on_skill_event(battle, source, "InvisibleShield", at, move |b| {
            let until = b.time() + duration;
            b.actor_mut(source).content_mut().insert(VeiledUntil(until));
        });
        Some(seconds)
    }),
    tick: Some(|battle, source, ability| {
        let veil = ability.config::<Veil>().unwrap();
        let now = battle.time();
        let actor = battle.actor_mut(source);
        if veil.has_skill {
            tick_skill(actor, "InvisibleShield", veil.initial);
        }
        let Some(until) = actor.content_mut().get_mut::<VeiledUntil>() else { return };
        if until.0 == 0. {
            return;
        }
        if now >= until.0 - 1e-9 {
            until.0 = 0.;
        }
        let active = until.0 > 0. && !actor.is_hidden();
        veil_area(battle, source, active.then_some(veil.radius));
    }),
    death: Some(|battle, source, ability, _| {
        let veil = ability.config::<Veil>().unwrap();
        veil_area(battle, source, None);
        super::split::scatter(battle, source, veil.count);
    }),
    ..Hooks::EMPTY
};
