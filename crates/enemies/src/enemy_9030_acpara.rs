use super::*;
use simcore_model::math::hypot;

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("Aura.range_radius", 1.5)
}

// Each parasite adds a layer to the same effect. When the
// host is killed the combined effect summons only once.
#[derive(Debug)]
struct Replaced;

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    companion_death: Some(|battle, i, fallen, ability, reason| {
        let source = &battle.actors()[i];
        let victim = &battle.actors()[fallen];
        if reason != DeathReason::Killed
            || fallen == i
            || !victim.is_enemy()
            || source.flag(Flag::Silence)
            || source.child_key() == Some(victim.key())
            || victim.content().get::<Replaced>().is_some()
        {
            return;
        }
        let (x, y) = source.position();
        let (vx, vy) = victim.position();
        let radius = *ability.config::<f64>().unwrap();
        if hypot(vx - x, vy - y) <= radius + 1e-9 {
            battle.actor_mut(fallen).content_mut().insert(Replaced);
            battle.replace_fallen_enemy(i, fallen);
        }
    }),
    ..Hooks::EMPTY
};
