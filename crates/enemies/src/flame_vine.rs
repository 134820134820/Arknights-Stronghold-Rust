use super::*;
use simcore_engine::engine::DamageEvent;
#[derive(Clone, Debug)]
pub(super) struct Params {
    ramp: f64,
    span: f64,
    first: f64,
    normal: f64,
}
pub(super) fn read(a: AbilityInput<'_>) -> Params {
    Params {
        ramp: a.talent_or("pow.add_max_atk", 0.),
        span: a.talent_or("pow.time", 0.),
        first: a.talent_or("pow.attack@ep_damage_ratio", 0.),
        normal: a.talent_or("pow.attack@ep_damage_ratio_normal", 0.),
    }
}
const STEP: f64 = 0.1;

#[derive(Debug, Default)]
struct Ramp {
    clock: Beat,
    steps: u32,
    spent: bool,
}
pub(super) fn burn(b: &mut Battle, i: usize, j: usize, amount: f64) {
    if amount > 0. && b.actors()[j].is_alive() {
        let mut d = DamageEvent::classified(
            Some(i), DamageType::Element, amount,
            DamagePath::NotApplicable,
            AttackType::None,
        );
        d.element = Some("burn");
        d.tags.push("enemyAbility");
        b.deal_damage(j, d);
    }
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let p = a.config::<Params>().unwrap();
        let dt = b.dt();
        let e = b.actor_mut(i);
        let s = e.content_mut().get_or_default::<Ramp>();
        if s.spent || p.span <= 0. || !s.clock.advance(dt, Cadence::delayed(STEP)) {
            return;
        }
        s.steps += 1;
        let ratio = (f64::from(s.steps) * STEP / p.span).min(1.);
        let mut f = Buff::new("ab:pow", json!({"atkPct": p.ramp * ratio}));
        f.persist = true;
        e.put(f);
    }),
    dealt: Some(|b, i, j, a, _, _| {
        let p = a.config::<Params>().unwrap();
        if std::mem::replace(
            &mut b
                .actor_mut(i)
                .content_mut()
                .get_or_default::<Ramp>()
                .spent,
            true,
        ) {
            burn(b, i, j, b.actors()[i].attack() * p.normal);
            return;
        }
        let (r, c) = b.actors()[j].tile();
        let area: Vec<_> = (0..b.actors().len())
            .filter(|&t| {
                let (y, x) = b.actors()[t].tile();
                j != t && b.enemy_area_selectable(i, t) && (y - r).abs().max((x - c).abs()) <= 1
            })
            .collect();
        for t in std::iter::once(j).chain(area) {
            if t != j {
                helpers::hurt(
                    b, Some(i), t, b.actors()[i].attack(), DamageType::Arts,
                    DamagePath::Melee,
                    AttackType::Splash,
                );
            }
            burn(b, i, t, b.actors()[i].attack() * p.first);
        }
        b.actor_mut(i).remove("ab:pow");
    }),
    ..Hooks::EMPTY
};
