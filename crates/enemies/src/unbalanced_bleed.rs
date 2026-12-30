// Enemies that take periodic damage while being displaced.
use super::*;
use simcore_engine::engine::{AttackType, DamageEvent};
#[derive(Clone, Debug)]
pub(super) struct Params {
    ice: bool,
    damage: f64,
    period: f64,
    scale: f64,
    cold: f64,
}
#[derive(Debug, Default)]
struct Bleed {
    poll: Beat,
    blood: Option<Beat>,
}
pub(super) fn read(a: AbilityInput<'_>) -> Params {
    // Both forms share the retained timer and the death blast.
    let ice = matches!(a.key, "enemy_1191_krgrg" | "enemy_1191_krgrg_2");
    let mut period = a.talent_or("unbalanced_bleed.interval", if ice { 0.066 } else { 0. });
    if !ice && period > 0. {
        period = period.max(CLIP_FRAME);
    }
    Params {
        ice,
        period,
        damage: a.talent_or("unbalanced_bleed.damage", 0.),
        scale: a.talent_or("boom.atk_scale", 1.),
        cold: a.talent_or("boom.cold", 0.),
    }
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let dt = b.dt();
        let Some(p) = a.config::<Params>() else {
            return;
        };
        if p.damage <= 0. || p.period <= 0. {
            return;
        }
        let unbalanced = b.actors()[i].is_unbalanced();
        let state = b.actor_mut(i).content_mut().get_or_default::<Bleed>();
        let clock = Cadence::delayed(p.period);
        if state.poll.advance(dt, clock) && unbalanced != state.blood.is_some() {
            state.blood = unbalanced.then(Beat::default);
            return;
        }
        if state.blood.as_mut().is_some_and(|blood| blood.advance(dt, clock)) {
            let mut d = DamageEvent::classified(
                None, DamageType::True, p.damage,
                DamagePath::NotApplicable,
                AttackType::Buff,
            );
            d.tags = vec!["dot", "periodic"];
            if !p.ice {
                d.tags.push("unbalanced");
            }
            // Bleeding applies periodic damage to the bearer.
            d.tags.push(simcore_engine::engine::DAMAGE_WITHOUT_MODIFY);
            d.no_sp = true;
            b.deal_damage(i, d);
        }
    }),
    death: Some(|b, i, a, _| {
        if let Some(p) = a.config::<Params>()
            && p.ice
        {
            death_blast::blast(b, i, 1.2, 1.65, DamageType::Arts, p.scale, p.cold, true);
        }
    }),
    ..Hooks::EMPTY
};
