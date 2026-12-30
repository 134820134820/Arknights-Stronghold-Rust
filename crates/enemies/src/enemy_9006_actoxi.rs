use super::helpers::area_allies;
use super::*;
use simcore_engine::engine::{AttackType, DamageEvent, EnemyShotTarget};

#[derive(Clone, Copy, Debug)]
pub(super) struct Cloud {
    radius: f64,
    interval: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Cloud {
    Cloud {
        radius: 1.5 * input.talent_or("1.projectile_range", 0.8),
        interval: input.talent_or("1.interval", 1.),
        scale: input.talent_or("1.damage_atk_scale", 0.),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, enemy, _| battle.actor_mut(enemy).set_enemy_attack_form(DamageType::Phys, true)),
    death: Some(death),
    ..Hooks::EMPTY
};

fn death(battle: &mut Battle, enemy: usize, ability: &EnemyAbility, killer: Option<usize>) {
    let actor = &battle.actors()[enemy];
    let Some(cloud) = ability.config::<Cloud>().copied() else {
        return;
    };
    if actor.flag(Flag::Silence) {
        return;
    }
    let amount = actor.attack() * cloud.scale;
    let (x, y) = actor.position();
    if let Some(target) = killer.filter(|&i| {
        let ally = &battle.actors()[i];
        ally.is_alive() && !ally.is_enemy()
    }) {
        // The shot belongs to the enemy that fired it, even though the cloud it leaves has no source.
        battle.enemy_projectile(
            enemy,
            EnemyShotTarget::Homing(target),
            5.,
            true,
            move |battle, _, x, y| poison_cloud(battle, cloud, x, y, amount),
        );
    } else {
        poison_cloud(battle, cloud, x, y, amount);
    }
}

const LASTS: f64 = 10.;

/// The cloud marks its targets on landing. They take periodic damage wherever they go.
fn poison_cloud(battle: &mut Battle, cloud: Cloud, x: f64, y: f64, amount: f64) {
    let poisoned: Vec<_> = area_allies(battle, None, x, y, cloud.radius)
        .map(|j| (j, battle.actors()[j].deployment()))
        .collect();
    let mut left = LASTS;
    battle.schedule_periodic(Cadence::delayed(cloud.interval), None, move |battle| {
        left -= cloud.interval;
        if left <= 1e-6 {
            return false;
        }
        for &(j, deployment) in &poisoned {
            let ally = &battle.actors()[j];
            if !ally.is_alive() || ally.deployment() != deployment {
                continue;
            }
            let mut hit = DamageEvent::classified(
                None, DamageType::Arts, amount,
                DamagePath::NotApplicable,
                AttackType::Buff,
            );
            hit.is_skill = true;
            hit.no_sp = true;
            hit.ignore_select = true;
            hit.tags = vec!["enemyAbility", "poison"];
            battle.deal_damage(j, hit);
        }
        true
    });
}
