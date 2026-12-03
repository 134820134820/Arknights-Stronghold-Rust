use super::*;

#[derive(Debug)]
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
    actor.content_mut().insert(SkillCooldown(initial));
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
        let p = ability.config::<Params>().unwrap();
        let now = battle.time();
        let actor = battle.actor_mut(i);
        if p.cooldown <= 0.
            || !tick_cooldown(actor, p.initial)
            || !actor.can_cast_enemy_skill(now, true)
        {
            return;
        }
        let target = battle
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
            .map(|(j, _)| j);
        if let Some(j) = target {
            let mut buff = Buff::new("reg:weaken", json!({"atkMul": p.attack}));
            buff.left = p.duration;
            battle.actor_mut(j).put(buff);
            battle
                .actor_mut(i)
                .content_mut()
                .insert(SkillCooldown(p.cooldown));
        }
    }),
    ..Hooks::EMPTY
};
