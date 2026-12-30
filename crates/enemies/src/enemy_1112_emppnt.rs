use super::*;
use simcore_engine::engine::DamageEvent;
use simcore_model::math::hypot;

pub(super) fn read(_: AbilityInput<'_>) {}

pub(super) const HOOKS: Hooks = Hooks {
    prepare_strike: Some(|_, _, _, _, profile| profile.defer_hit = true),
    after_attack: Some(|battle, source, _, targets, _| {
        let attack = battle.actors()[source].attack();
        for &(target, _) in targets {
            let (x, y) = battle.actors()[target].position();
            battle.after_effect(3., false, move |battle| {
                for target in 0..battle.actors().len() {
                    let (tx, ty) = battle.actors()[target].position();
                    if hypot(tx - x, ty - y) <= 1.45 + 1e-9
                        && battle.enemy_area_selectable(source, target)
                    {
                        let mut damage = DamageEvent::classified(
                            None, DamageType::Phys, attack,
                            DamagePath::Ranged,
                            AttackType::Normal,
                        );
                        damage.tags = vec!["enemyAbility", "shell"];
                        battle.deal_damage(target, damage);
                    }
                }
            });
        }
    }),
    ..Hooks::EMPTY
};
