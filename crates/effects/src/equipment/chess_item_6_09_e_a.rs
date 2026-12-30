use simcore_engine::engine::Cadence;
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
    cast_at_loan: Option<u32>,
}

pub(super) fn apply(unit: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    effects.add_seat_hook(Drain::read(unit, tag, p));
}

impl Drain {
    fn read(unit: usize, tag: &str, p: &Value) -> Self {
        Self {
            unit,
            tag: tag.into(),
            atk: n(&p["atk"]),
            aspd: n(&p["attack_speed"]),
            ratio: n(&p["hp_ratio_base"]),
            cast_at_loan: None,
            can_double: n(&p["can_double"]) != 0.,
        }
    }

    fn core(&self) -> String {
        format!("{}:core", self.tag)
    }

    fn factor(&self, b: &Battle, unit: usize) -> f64 {
        let actor = &b.actors()[unit];
        if self.can_double && self.cast_at_loan != Some(actor.skill_casts()) && crate::skill_running(actor) {
            2.
        } else {
            1.
        }
    }

    fn hold_stats(&self, b: &mut Battle, unit: usize) {
        if self.atk == 0. && self.aspd == 0. {
            return;
        }
        let mul = self.factor(b, unit);
        let mut mods = modifiers(self.atk * mul, 0., 0.);
        if self.aspd != 0. {
            mods.insert("aspd".into(), json!(self.aspd * mul));
        }
        let core = self.core();
        let mut buff = Buff::new(&core, Value::Object(mods));
        buff.persist = true;
        b.hold_own_buff(unit, &core, Some(buff));
    }

    fn drain(&self, b: &mut Battle, unit: usize) {
        let a = &b.actors()[unit];
        if a.alive {
            b.pay_nonlethal_hp_cost(unit, a.max_hp() * self.ratio * self.factor(b, unit));
        }
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |b| start(b, Landing::Opening));
    // The doubled attack and attack speed already count for what the skill does as it starts.
    hooks.on_skill_open.on(0, false, |b, unit, _| skill_changed(b, unit));
    hooks.on_skill_end.on(0, false, |b, unit, _| skill_changed(b, unit));
}

fn skill_changed(b: &mut Battle, unit: usize) {
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let doubling: Vec<_> = effects
        .seat_hooks::<Drain>()
        .iter()
        .filter(|d| d.unit == local && d.can_double)
        .cloned()
        .collect();
    for d in doubling {
        d.hold_stats(b, unit);
    }
}

pub(super) fn start(b: &mut Battle, landing: Landing) {
    for (unit, d) in landing.items::<Drain>(b, |effect| effect.unit) {
        let stats = d.clone();
        b.hold_aura_on(unit, Watch::ANYONE, move |b| stats.hold_stats(b, unit));
        if d.ratio > 0. {
            b.schedule_periodic(Cadence::delayed(1.), Some(unit), move |b| {
                d.drain(b, unit);
                true
            });
        }
    }
}

/// The clocks of a lent copy. Its `Drain` itself is leased with the item's listeners.
pub(super) fn lend(b: &mut Battle, unit: usize, tag: &str, p: &Value, scope: &shadow::ItemScope) {
    let mut d = Drain::read(unit, tag, p);
    d.cast_at_loan = Some(b.actors()[unit].skill_casts());
    scope.track(unit, &d.core());
    d.hold_stats(b, unit);
    let stats = d.clone();
    scope.hold(b, unit, move |b, _| stats.hold_stats(b, unit));
    if d.ratio > 0. {
        scope.every(b, unit, Cadence::delayed(1.), move |b, _| d.drain(b, unit));
    }
}
