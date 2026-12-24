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
#[derive(Debug)]
struct Ramp {
    start: f64,
    spent: bool,
}
pub(super) fn burn(b: &mut Battle, i: usize, j: usize, amount: f64) {
    if amount > 0. && b.actors()[j].is_alive() {
        let mut d = DamageEvent::new(Some(i), DamageType::Element, amount);
        d.element = Some("burn");
        d.tags.push("enemyAbility");
        b.deal_damage(j, d);
    }
}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, _| {
        let start = b.time();
        b.actor_mut(i).content_mut().insert(Ramp {
            start,
            spent: false,
        });
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let p = a.config::<Params>().unwrap();
        let now = b.time();
        let e = b.actor_mut(i);
        if !half_second_pulse(e) {
            return;
        }
        let s = e.content().get::<Ramp>().unwrap();
        if s.spent || p.span <= 0. {
            return;
        }
        let mut f = Buff::new(
            "ab:pow",
            json!({"atkPct":p.ramp*((now-s.start)/p.span).min(1.)}),
        );
        f.persist = true;
        e.put(f);
    }),
    dealt: Some(|b, i, j, a, _, _| {
        let p = a.config::<Params>().unwrap();
        if std::mem::replace(
            &mut b
                .actor_mut(i)
                .content_mut()
                .get_mut::<Ramp>()
                .unwrap()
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
                helpers::hurt(b, Some(i), t, b.actors()[i].attack(), DamageType::Arts);
            }
            burn(b, i, t, b.actors()[i].attack() * p.first);
        }
        b.actor_mut(i).remove("ab:pow");
    }),
    after_attack: Some(|b, i, _, _| {
        let (x, y) = b.actors()[i].position();
        for t in b.actors_mut() {
            if t.key() == "enemy_10065_ftzlc"
                && t.is_alive()
                && !t.is_hidden()
                && t.body_near(x, y, 1.5)
            {
                t.content_mut().insert(death_blast::Ignited);
            }
        }
    }),
    ..Hooks::EMPTY
};
