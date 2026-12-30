use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    shots: u32,
    cooldown: f64,
    pause: f64,
    blast: f64,
    cold: f64,
}

const FLAME: &str = "Flame";
const BEGIN: f64 = 0.6;
const LOOP: f64 = 1.0;

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        shots: input.talent_or("Boom.attack@times", 3.).max(1.) as u32,
        cooldown: input.talent_or("Boom.attack@cooldown", 4.),
        pause: input.talent_or("Boom.attack@attack_cd", 3.),
        blast: input.talent_or("Boom.atk_scale", 1.),
        cold: input.talent_or("Boom.freeze", 0.),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        suppress: true,
        ..Default::default()
    }),
    attack_turn: Some(channel),
    status_applied: Some(|battle, i, _, status| {
        let actor = battle.actor_mut(i);
        if status == Status::Tremble && actor.blocker().is_some() {
            detach_skill(actor, FLAME);
        }
    }),
    tick: Some(tick),
    tick_hidden: true,
    death: Some(death),
    ..Hooks::EMPTY
};

/// When the last channel began and, while it runs, its serial.
#[derive(Debug)]
struct Channel {
    began: f64,
    serial: Option<u64>,
}

fn channel(battle: &mut Battle, i: usize, ability: &EnemyAbility, _: bool) -> Option<f64> {
    let &Params { shots, cooldown, .. } = ability.config().unwrap();
    let now = battle.time();
    let actor = &battle.actors()[i];
    if actor.content().get::<Channel>().is_some_and(|c| c.serial.is_some() || now < c.began + cooldown - 1e-9)
        || actor.is_born()
        || (actor.blocker().is_some() && actor.flag(Flag::Tremble))
        || actor.attack() <= 0.
    {
        return None;
    }
    let radius = actor.enemy_definition()?.range_radius;
    let target = match battle.enemy_skill_targets(i, radius).first() {
        Some(&target) => target,
        None => actor.blocker()?,
    };
    let deployment = battle.actors()[target].deployment();
    let actor = battle.actor_mut(i);
    begin_skill(actor, FLAME, 0., cooldown);
    let serial = Some(cast_serial(actor, FLAME));
    actor.content_mut().insert(Channel { began: now, serial });
    let attack = battle.begin_enemy_attack(i, DamageType::Arts);
    for shot in 0..shots {
        on_skill_event(battle, i, FLAME, BEGIN + LOOP * f64::from(shot), move |battle| {
            let struck = &battle.actors()[target];
            if !struck.is_alive() || struck.deployment() != deployment {
                detach_skill(battle.actor_mut(i), FLAME);
                return;
            }
            let hit = attack.damage(
                DamageType::Arts, battle.actors()[i].attack(),
                DamagePath::Melee,
                AttackType::Normal,
            );
            battle.deal_damage(target, hit);
        });
    }
    Some(cooldown)
}

/// Finishing or interrupting the channel disarms the caster for the attack cooldown.
fn tick(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let actor = battle.actor_mut(i);
    tick_skill(actor, FLAME, 0.);
    let Some(serial) = actor.content().get::<Channel>().and_then(|c| c.serial) else {
        return;
    };
    if cast_running(actor, FLAME, serial) {
        return;
    }
    actor.content_mut().get_mut::<Channel>().unwrap().serial = None;
    let mut disarm = Buff::new("ab:winbomAttackCd", Value::Null);
    disarm.left = ability.config::<Params>().unwrap().pause;
    disarm.flags = json!({"disarm": true});
    actor.put(disarm);
}

fn death(battle: &mut Battle, i: usize, ability: &EnemyAbility, _: Option<usize>) {
    let &Params { blast, cold, .. } = ability.config().unwrap();
    death_blast::blast(battle, i, 1., 1.55, DamageType::Arts, blast, cold, false);
}
