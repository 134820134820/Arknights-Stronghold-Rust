use super::enemy_1216_cansld::put_the_gun_away;
use super::*;

const MARK: &str = "reg:noAtkHeal";

#[derive(Clone, Debug)]
pub(super) struct Params {
    scale: f64,
    duration: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        scale: input.talent_or("shotbuff.attack@headshot_atk_scale", 1.5),
        duration: input.talent_or("shotbuff.attack@headshot_disarmed_duration", 15.),
    }
}

#[derive(Debug, Default)]
struct Headshot {
    spent: bool,
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..Default::default()
    }),
    // Head shots while the shot's SP is there.
    spawn: Some(|battle, i, _| battle.actor_mut(i).switch_enemy_mode(1)),
    tick: Some(|battle, i, _| {
        let now = battle.time();
        let actor = battle.actor_mut(i);
        if actor.content().get::<Headshot>().is_some_and(|shot| shot.spent) {
            put_the_gun_away(actor, now);
        }
    }),
    lock_targets: Some(select),
    hit_out: Some(hit),
    after_attack: Some(spend),
    dealt: Some(disarm),
    ..Hooks::EMPTY
};

fn select(
    battle: &mut Battle,
    source: usize,
    _: &EnemyAbility,
    locks: &mut Vec<usize>,
) {
    let actor = &battle.actors()[source];
    if actor.blocker().is_some() || actor.content().get::<Headshot>().is_some_and(|s| s.spent) {
        return;
    }
    let Some(def) = actor.enemy_definition() else {
        return;
    };
    let (x, y) = actor.position();
    let mut free: Vec<_> = helpers::area_allies(battle, source, x, y, def.range_radius)
        .filter(|&i| {
            let ally = &battle.actors()[i];
            !ally.flag(Flag::Camou)
                && !ally.is_flying()
                && !ally.buffs().iter().any(|buff| buff.key == MARK)
        })
        .collect();
    battle.sort_enemy_attack_targets(source, &mut free);
    if let Some(&target) = free.first() {
        locks.clear();
        locks.push(target);
    }
}

fn hit(
    _: &mut Battle,
    _: usize,
    _: usize,
    ability: &EnemyAbility,
    event: &mut DamageEvent,
) {
    if let Some(params) = ability.config::<Params>()
        && headshot(event)
    {
        // Headshots scale the attack before defense or resistance applies.
        event.amount *= params.scale;
    }
}

fn headshot(event: &DamageEvent) -> bool {
    event.is_attack() && event.path == DamagePath::Ranged
}

fn spend(battle: &mut Battle, source: usize, _: &EnemyAbility, _: &[(usize, u32)], _: AttackCast) {
    let actor = battle.actor_mut(source);
    let state = actor.content_mut().get_or_default::<Headshot>();
    if std::mem::replace(&mut state.spent, true) {
        return;
    }
    if let Some(def) = actor.enemy_definition() {
        actor.set_enemy_attack_form(def.dmg_type, true);
        actor.switch_enemy_mode_before_attack(0);
    }
}

fn disarm(
    battle: &mut Battle,
    source: usize,
    target: usize,
    ability: &EnemyAbility,
    event: &DamageEvent,
    _: f64,
) {
    let Some(params) = ability.config::<Params>() else {
        return;
    };
    if !headshot(event)
        || params.duration <= 0.
        || !battle.actors()[target].is_alive()
    {
        return;
    }
    battle.status(source, target, Status::Disarm, params.duration);
    battle.status(source, target, Status::Silence, params.duration);
    let actor = battle.actor_mut(target);
    let mut mark = Buff::new(MARK, Value::Null);
    mark.left = actor
        .buffs()
        .iter()
        .find(|buff| buff.key == MARK)
        .map_or(params.duration, |buff| buff.left.max(params.duration));
    actor.put(mark);
}
