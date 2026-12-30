use super::*;
use simcore_engine::engine::DamageEvent;

const WALL_COOLDOWN: f64 = 5.;

/// When it can be hurt by a wall again.
#[derive(Debug, Default)]
struct WallAt(f64);

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("hitWall.value", 0.)
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let now = b.time();
        let a = b.actor_mut(i);
        // It is in mode 1 while it is off balance, and comes out of that with its attack ready.
        switch_mode(a, usize::from(a.is_unbalanced()));
        if !a.against_highland() || a.content().get::<WallAt>().is_some_and(|at| now < at.0 - 1e-9) {
            return;
        }
        a.content_mut().insert(WallAt(now + WALL_COOLDOWN));
        let mut hit = DamageEvent::classified(
            Some(i), DamageType::True, *ability.config::<f64>().unwrap(),
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        hit.tags = vec!["enemyAbility", "wallHit"];
        hit.is_skill = true;
        b.deal_damage(i, hit);
    }),
    ..Hooks::EMPTY
};
