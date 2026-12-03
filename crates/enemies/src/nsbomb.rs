// No JS kit (fid3 or upstream dev). 遮天面包机 / ·果酱款 enemy_10147_nsbomb(_2), from the real game:
// - talent Passive.interval 2.5, Passive.range_radius 1, Passive.atk_scale 2;
// - prefab Talents/Passive: PassiveBuffAbility enemy_nsbomb[passive] (not silenceable or stunnable; triggers each
//   `interval`, waiting the first interval) with ExtraAbilities Bomb: RangedAttack, SelfSelector, physical
//   (_damageType 1), projectile_enemy_nsbomb to INPUT_VEC3_WITH_TILE_HEIGHT (the point under it);
// - template enemy_nsbomb[passive] ON_BUFF_TRIGGER: IfConditions(CheckBlocked) fail → TriggerAbility Bomb;
// - projectile_enemy_nsbomb: reaches in 0.5 s (_onlyReachedInTime), hits on reaching, CircleCollider r 1,
//   ground targets of the other side, any number (_hitNumType INFINITY).
// [ASSUMED]: the ATK is read at the cast; the bomb lands even if the bread dies meanwhile (_stopWhenSourceInvalid 0).
use super::*;

const FLIGHT: f64 = 0.5; // projectile_enemy_nsbomb _onlyReachedInTime.

#[derive(Debug)]
pub(super) struct Params {
    interval: f64,
    radius: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        interval: input.talent_or("Passive.interval", 2.5).max(DT),
        radius: input.talent_or("Passive.range_radius", 1.),
        scale: input.talent_or("Passive.atk_scale", 2.),
    }
}

#[derive(Debug, Default)]
struct Clock(f64);

pub(super) fn bomb(battle: &mut Battle, source: usize, at: (f64, f64), radius: f64, amount: f64) {
    let targets: Vec<usize> = helpers::area_allies(battle, Some(source), at.0, at.1, radius)
        .filter(|&j| !battle.actors()[j].is_flying())
        .collect();
    for j in targets {
        helpers::enemy_hit(
            battle,
            Some(source),
            j,
            amount,
            DamageType::Phys,
            &["nsbomb"],
        );
    }
}

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let actor = battle.actor_mut(source);
    let clock = &mut actor.content_mut().get_or_default::<Clock>().0;
    *clock += DT;
    if *clock + 1e-9 < p.interval {
        return;
    }
    *clock -= p.interval;
    if actor.blocker().is_some() || actor.is_hidden() {
        return;
    }
    let at = actor.position();
    let amount = actor.attack() * p.scale;
    let radius = p.radius;
    battle.after_effect(FLIGHT, true, move |b| bomb(b, source, at, radius, amount));
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    tick_hidden: true,
    ..Hooks::EMPTY
};
