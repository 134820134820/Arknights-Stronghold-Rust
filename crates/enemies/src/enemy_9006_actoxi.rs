use super::helpers::{area_allies, enemy_hit};
use super::*;
use simcore_engine::engine::EnemyShotTarget;

#[derive(Clone, Copy, Debug)]
pub(super) struct Cloud {
    radius: f64,
    duration: f64,
    interval: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Cloud {
    Cloud {
        radius: input.talent_or("1.projectile_range", 0.8),
        duration: input.talent_or("1.projectile_life_time", 0.),
        interval: input.talent_or("1.interval", 1.),
        scale: input.talent_or("1.damage_atk_scale", 0.),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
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
            8., // tiles per second
            true,
            move |battle, _, x, y| poison_cloud(battle, enemy, cloud, x, y, amount),
        );
    } else {
        poison_cloud(battle, enemy, cloud, x, y, amount);
    }
}

// The first cloud hit waits a full interval.
// Each hit deals fixed damage credited to
// the dead enemy, whose outgoing buffs have
// expired. The simulation retains that source
// throughout the cloud's lifetime. Area
// selection is independent of the source.
fn poison_cloud(battle: &mut Battle, source: usize, cloud: Cloud, x: f64, y: f64, amount: f64) {
    let mut left = cloud.duration;
    battle.every_effect(cloud.interval, false, move |battle| {
        let targets: Vec<_> = area_allies(battle, None, x, y, cloud.radius).collect();
        for target in targets {
            enemy_hit(battle, Some(source), target, amount, DamageType::Arts, &["poison"]);
        }
        left -= cloud.interval;
        left > 1e-6
    });
}
