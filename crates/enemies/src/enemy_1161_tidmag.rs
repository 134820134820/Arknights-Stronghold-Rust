pub(super) use super::burn_hit::read;
use super::helpers::area_allies_in_cross;
use super::*;

fn burst(battle: &mut Battle, shot: Landing, kind: DamageType, _: &EnemyAbility) {
    let (x, y) = shot.point;
    let center = ((y + 0.5).floor() as i32, (x + 0.5).floor() as i32);
    let targets: Vec<_> = area_allies_in_cross(battle, shot.source(battle), center)
        .filter(|&j| Some(j) != shot.main_target()).collect();
    for j in targets {
        let mut event = shot.strike(battle, kind, 1., DamagePath::Ranged, AttackType::Normal);
        event.off_target = true;
        battle.deal_damage(j, event);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    supports_child: true,
    dealt: super::burn_hit::HOOKS.dealt,
    on_landing: Some(burst),
    ..Hooks::EMPTY
};
