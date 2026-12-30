use super::*;

#[derive(Debug, Default)]
struct Elapsed(Beat);

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("periodic_damage.damage", 0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        let dt = battle.dt();
        let elapsed = &mut battle
            .actor_mut(source)
            .content_mut()
            .get_or_default::<Elapsed>()
            .0;
        if !elapsed.advance(dt, Cadence::delayed(1.)) {
            return;
        }
        let amount = *ability.config::<f64>().unwrap();
        if amount > 0. {
            // Apply periodic damage to the bearer.
            let mut hit = DamageEvent::periodic(amount, None, DamagePath::NotApplicable, AttackType::Buff);
            hit.tags.push(simcore_engine::engine::DAMAGE_WITHOUT_MODIFY);
            battle.deal_damage(source, hit);
        }
    }),
    ..Hooks::EMPTY
};
