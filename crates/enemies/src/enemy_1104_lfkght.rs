use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    rebirth: f64,
    cooldown: f64,
    initial: f64,
    duration: f64,
    attack: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("AtkDesWeaken");
    Params {
        rebirth: input.talent_or("reborn.duration", 5.),
        cooldown: num(skill, "cooldown", 0.),
        initial: num(skill, "initCooldown", 0.),
        duration: num(&skill["bb"], "duration", 25.),
        attack: 1. + num(&skill["bb"], "atk", -0.5),
    }
}

#[derive(Debug)]
struct Reborn;

fn finish(battle: &mut Battle, i: usize, initial: f64) {
    let actor = battle.actor_mut(i);
    actor.finish_enemy_rebirth(1.);
    set_skill_timer(actor, "AtkDesWeaken", initial);
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        melee_damage: true,
        ..Default::default()
    }),
    prevent_death: Some(|battle, i, ability| {
        let p = ability.config::<Params>().unwrap();
        if battle.actors()[i].content().get::<Reborn>().is_some() {
            return false;
        }
        battle.actor_mut(i).content_mut().insert(Reborn);
        start_rebirth(battle, i, p.rebirth, None);
        if p.rebirth <= 0. {
            finish(battle, i, p.initial);
        }
        true
    }),
    buff_expired: Some(|battle, i, ability, key| {
        if key == "ab:reborn" && battle.actors()[i].is_alive() {
            finish(battle, i, ability.config::<Params>().unwrap().initial);
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        tick_skill(battle.actor_mut(i), "AtkDesWeaken", ability.config::<Params>().unwrap().initial);
    }),
    // AtkDesWeaken finds its own target, so it needs no target of the normal attack.
    attack_turn: Some(|battle, i, ability, _| {
        let p = ability.config::<Params>().unwrap();
        let actor = &battle.actors()[i];
        if p.cooldown <= 0.
            || !skill_turn::ready(actor, "AtkDesWeaken", p.initial)
            || !can_cast_skill(actor, battle.time(), "AtkDesWeaken")
        {
            return None;
        }
        weakest_target(battle)?;
        // The cast lasts 1.5 s and the weakening lands 0.4 s in.
        let cast = Cast::Clip(1.5);
        let actor = battle.actor_mut(i);
        let seconds = cast.seconds(actor);
        begin_skill(actor, "AtkDesWeaken", p.cooldown, seconds);
        let (attack, duration) = (p.attack, p.duration);
        // The target is chosen again when the effect lands, so a stronger operator deployed meanwhile, or one
        // weakened since the start, counts.
        on_skill_event(battle, i, "AtkDesWeaken", cast.at(&battle.actors()[i], 0.4), move |battle| {
            let Some(target) = weakest_target(battle) else {
                return;
            };
            let mut buff = Buff::new("reg:weaken", json!({"atkMul": attack}));
            buff.left = duration;
            battle.actor_mut(target).put(buff);
        });
        Some(seconds)
    }),
    ..Hooks::EMPTY
};

/// The operator with the highest ATK, leaving out those already weakened.
fn weakest_target(battle: &Battle) -> Option<usize> {
    battle
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, actor)| {
            !actor.is_enemy()
                && !actor.is_device()
                && actor.is_alive()
                && !actor.buffs().iter().any(|buff| buff.key == "reg:weaken")
        })
        .max_by(|(_, a), (_, b)| {
            let (taunt_a, seq_a) = a.enemy_target_priority();
            let (taunt_b, seq_b) = b.enemy_target_priority();
            a.attack()
                .total_cmp(&b.attack())
                .then_with(|| taunt_a.total_cmp(&taunt_b))
                .then_with(|| seq_a.cmp(&seq_b))
        })
        .map(|(j, _)| j)
}
