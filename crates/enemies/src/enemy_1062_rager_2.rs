use super::*;

#[derive(Debug, Default)]
struct Elapsed(f64);

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("periodic_damage.damage", 0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, source, ability| {
        let elapsed = &mut battle
            .actor_mut(source)
            .content_mut()
            .get_or_default::<Elapsed>()
            .0;
        *elapsed += DT;
        if *elapsed + 1e-9 < 1. {
            return;
        }
        *elapsed -= 1.;
        let amount = *ability.config::<f64>().unwrap();
        if amount > 0. {
            // rager_periodic_damage_nomodi: template periodic_damage_without_modify (_damageWithoutModify, a label only).
            let mut hit = DamageEvent::periodic(amount, None);
            hit.tags.push(simcore_engine::engine::DAMAGE_WITHOUT_MODIFY);
            battle.deal_damage(source, hit);
        }
    }),
    ..Hooks::EMPTY
};
