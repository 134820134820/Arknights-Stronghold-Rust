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
struct Elapsed(f64);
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
        let now = b.time();
        if !b.actors()[i].displacement_active(now) || p.damage <= 0. || p.period <= 0. {
            if !p.ice {
                b.actor_mut(i).content_mut().get_or_default::<Elapsed>().0 = 0.;
            }
            return;
        }
        b.actor_mut(i).content_mut().get_or_default::<Elapsed>().0 += dt;
        for _ in 0..if p.ice { 4 } else { 8 } {
            if !b.actors()[i].is_alive() {
                break;
            }
            let elapsed = &mut b.actor_mut(i).content_mut().get_or_default::<Elapsed>().0;
            if *elapsed < p.period - 1e-9 {
                break;
            }
            *elapsed -= p.period;
            let mut d = DamageEvent::new(None, DamageType::True, p.damage);
            d.tags = vec!["dot", "periodic"];
            if !p.ice {
                d.tags.push("unbalanced");
            }
            d.attack_type = AttackType::Buff;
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
