use super::*;

#[derive(Debug)]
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

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        let veil = ability.config::<Veil>().unwrap();
        let now = battle.time();
        let actor = battle.actor_mut(source);
        if veil.has_skill
            && tick_cooldown(actor, veil.initial)
            && actor.can_cast_enemy_skill(now, false)
        {
            actor
                .content_mut()
                .insert(SkillCooldown(veil.cooldown.max(DT)));
            actor.content_mut().insert(VeiledUntil(now + veil.duration));
        }
        if actor.is_hidden()
            || !actor
                .content()
                .get::<VeiledUntil>()
                .is_some_and(|until| now < until.0 - 1e-9)
        {
            return;
        }
        let (x, y) = actor.position();
        for (target, actor) in battle.actors_mut().iter_mut().enumerate() {
            if target == source
                || !actor.is_enemy()
                || !actor.is_alive()
                || actor.is_hidden()
                || !actor.body_near(x, y, veil.radius)
            {
                continue;
            }
            let mut buff = Buff::new("ab:veiled", Value::Null);
            buff.left = actor
                .buffs()
                .iter()
                .find(|b| b.key == buff.key)
                .map_or(0.1, |b| b.left.max(0.1));
            buff.flags = json!({"stealth": true});
            buff.stealth_restore = 0.;
            actor.put(buff);
        }
    }),
    death: Some(|battle, source, ability, _| {
        let (x, y) = battle.actors()[source].position();
        for _ in 0..ability.config::<Veil>().unwrap().count {
            let px = x + (battle.rng_draw() - 0.5);
            let py = y + (battle.rng_draw() - 0.5);
            let (px, py) = if battle.ground_at(px, py) {
                (px, py)
            } else {
                (x, y)
            };
            let delay = battle.rng_draw() * 0.7;
            battle.after_effect(delay, true, move |battle| {
                battle.spawn_child_at(
                    source,
                    px,
                    py,
                    WaveChildSpawn {
                        counted: true,
                        ..Default::default()
                    },
                );
            });
        }
    }),
    ..Hooks::EMPTY
};
