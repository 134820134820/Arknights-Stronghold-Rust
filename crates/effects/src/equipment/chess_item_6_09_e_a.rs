use super::*;
use simcore_engine::engine::Buff;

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
    hooks.on_effect_setup.on(0, true, |b| {
        let effects: Vec<_> = b
            .player_effect_rosters()
            .flat_map(|(effects, roster)| {
                effects
                    .seat_hooks::<Drain>()
                    .iter()
                    .cloned()
                    .map(move |mut effect| {
                        effect.unit += roster.start;
                        effect
                    })
            })
            .collect();
        for d in effects {
            let unit = d.unit;
            let can_double = d.can_double;
            let ratio = d.ratio;
            let core = format!("{}:core", d.tag);
            let noheal = format!("{}:noheal", d.tag);
            b.every_owned_effect(unit, 0.5, true, move |b| {
                let a = b.actor_mut(unit);
                let doubled = can_double && a.active;
                let mul = if doubled { 2. } else { 1. };
                if d.atk != 0. || d.aspd != 0. {
                    let mut mods = modifiers(d.atk * mul, 0., 0.);
                    if d.aspd != 0. {
                        mods.insert("aspd".into(), json!(d.aspd * mul));
                    }
                    let mut buff = Buff::new(&core, Value::Object(mods));
                    buff.persist = true;
                    a.put(buff);
                }
                if doubled {
                    let mut buff = Buff::new(&noheal, Value::Null);
                    buff.flags = json!({"noHeal": true});
                    buff.left = 0.6;
                    a.put(buff);
                } else {
                    a.remove(&noheal);
                }
                true
            });
            if ratio > 0. {
                b.every_owned_effect(unit, 1., false, move |b| {
                    let a = &b.actors()[unit];
                    if a.alive && a.hp() > 1. {
                        let mul = if can_double && a.active { 2. } else { 1. };
                        let loss = (a.max_hp() * ratio * mul).min(a.hp() - 1.);
                        b.lose_hp(unit, loss, None, &[]);
                    }
                    true
                });
            }
        }
    });
}
