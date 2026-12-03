use super::*;

pub(super) fn read(_: AbilityInput<'_>) {}

pub(super) const HOOKS: Hooks = Hooks {
    hit_out: Some(|battle, enemy, _, _, event| {
        if event.is_attack && battle.terrain_at_actor(enemy) == Some("infection") {
            event.kind = DamageType::Arts;
        }
    }),
    ..Hooks::EMPTY
};
