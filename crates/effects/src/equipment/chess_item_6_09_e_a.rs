// 汲取者之心.
use super::*;
use simcore_engine::engine::{Battle, Buff, hooks::Watch};

#[derive(Clone, Debug)]
struct Drain {
    unit: usize,
    tag: String,
    atk: f64,
    aspd: f64,
    ratio: f64,
    can_double: bool,
}

pub(super) fn apply(unit: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    effects.add_seat_hook(Drain {
        unit,
        tag: tag.into(),
        atk: n(&p["atk"]),
        aspd: n(&p["attack_speed"]),
        ratio: n(&p["hp_ratio_base"]),
        can_double: n(&p["can_double"]) != 0.,
    });
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |b| start(b, Landing::Opening));
}

pub(super) fn start(b: &mut Battle, landing: Landing) {
    for (unit, d) in landing.items::<Drain>(b, |effect| effect.unit) {
        let can_double = d.can_double;
        let ratio = d.ratio;
        let core = format!("{}:core", d.tag);
        if d.atk != 0. || d.aspd != 0. {
            b.hold_aura_on(unit, Watch::ANYONE, move |b| {
                let doubled = can_double && b.actors()[unit].active;
                let mul = if doubled { 2. } else { 1. };
                let mut mods = modifiers(d.atk * mul, 0., 0.);
                if d.aspd != 0. {
                    mods.insert("aspd".into(), json!(d.aspd * mul));
                }
                let mut buff = Buff::new(&core, Value::Object(mods));
                buff.persist = true;
                b.hold_own_buff(unit, &core, Some(buff));
            });
        }
        if ratio > 0. {
            b.every_owned_effect(unit, 1., false, move |b| {
                let a = &b.actors()[unit];
                if a.alive {
                    let mul = if can_double && a.active { 2. } else { 1. };
                    b.pay_nonlethal_hp_cost(unit, a.max_hp() * ratio * mul);
                }
                true
            });
        }
    }
}

pub(super) fn lend(
    b: &mut Battle,
    unit: usize,
    tag: &str,
    p: &Value,
    scope: &shadow::ItemScope,
) {
    let atk = n(&p["atk"]);
    let aspd = n(&p["attack_speed"]);
    let ratio = n(&p["hp_ratio_base"]);
    let can_double = n(&p["can_double"]) != 0.;
    let core = format!("{tag}:core");
    if atk != 0. || aspd != 0. {
        scope.track(unit, &core);
        scope.hold(b, unit, move |b, _| {
            let doubled = can_double && b.actors()[unit].active;
            let mul = if doubled { 2. } else { 1. };
            let mut mods = modifiers(atk * mul, 0., 0.);
            if aspd != 0. {
                mods.insert("aspd".into(), json!(aspd * mul));
            }
            let mut buff = Buff::new(&core, Value::Object(mods));
            buff.persist = true;
            b.hold_own_buff(unit, &core, Some(buff));
        });
    }
    if ratio > 0. {
        scope.every(b, unit, 1., false, move |b, _| {
            let a = &b.actors()[unit];
            if a.alive {
                let mul = if can_double && a.active { 2. } else { 1. };
                b.pay_nonlethal_hp_cost(unit, a.max_hp() * ratio * mul);
            }
        });
    }
}
