use super::*;
use simcore_engine::engine::DamageEvent;
pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("hitWall.value", 0.)
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let now = b.time();
        let a = b.actor_mut(i);
        // It is in mode 1 while it is off balance, and comes out of that with its attack ready.
        switch_mode(a, usize::from(a.displacement_active(now)));
        let Some((dx, dy, d)) = displaced(a) else {
            return;
        };
        let (x, y) = a.position();
        let (x, y) = (x + dx / d * 0.6, y + dy / d * 0.6);
        if b.low_at(x, y) && b.ground_at(x, y) {
            return;
        }
        let mut hit = DamageEvent::new(None, DamageType::True, *ability.config::<f64>().unwrap());
        hit.tags = vec!["enemyAbility", "wallHit"];
        hit.is_skill = true;
        b.deal_damage(i, hit);
    }),
    ..Hooks::EMPTY
};
