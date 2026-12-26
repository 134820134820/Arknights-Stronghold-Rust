use super::*;

pub(super) fn read(_: AbilityInput<'_>) {}

/// Seconds between two looks at the ground.
const LOOK: f64 = 0.5;

/// Seconds since the last look.
#[derive(Debug, Default)]
struct Looked(f64);

/// One mode on originium, the other off it. The first look comes LOOK after a mode begins.
pub(super) fn follow_the_ground(battle: &mut Battle, i: usize, _: &EnemyAbility) {
    let dt = battle.dt();
    let looked = &mut battle.actor_mut(i).content_mut().get_or_default::<Looked>().0;
    *looked += dt;
    if *looked < LOOK - 1e-9 {
        return;
    }
    *looked -= LOOK;
    let mode = usize::from(battle.terrain_at_actor(i) == Some("infection"));
    battle.actor_mut(i).switch_enemy_mode(mode);
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(follow_the_ground),
    hit_out: Some(|battle, enemy, _, _, event| {
        if event.is_attack && battle.terrain_at_actor(enemy) == Some("infection") {
            event.kind = DamageType::Arts;
        }
    }),
    ..Hooks::EMPTY
};
