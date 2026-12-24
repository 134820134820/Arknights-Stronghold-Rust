use super::*;
use simcore_engine::engine::Battle;

#[derive(Debug, Clone)]
struct Watch {
    unit: usize,
    tag: String,
    scale: f64,
    minimum: f64,
    speed: f64,
}

pub(super) fn apply(unit: usize, tag: &str, _: &str, p: &Value, e: &mut PlayerEffects) {
    e.add_seat_hook(Watch::read(unit, tag, p));
}

pub(super) fn lend(b: &mut Battle, unit: usize, tag: &str, p: &Value, scope: &shadow::ItemScope) {
    let watch = Watch::read(unit, tag, p);
    watch.install_cost(b, scope);
    watch.install_timer(b, scope);
}

pub(super) fn start_costs(b: &mut Battle, landing: Landing) {
    for (unit, watch) in landing.items::<Watch>(b, |watch| watch.unit) {
        Watch { unit, ..watch }.install_cost(b, &shadow::ItemScope::default());
    }
}

pub(super) fn start_timers(b: &mut Battle, landing: Landing) {
    for (unit, watch) in landing.items::<Watch>(b, |watch| watch.unit) {
        Watch { unit, ..watch }.install_timer(b, &shadow::ItemScope::default());
    }
}

pub(super) fn install(h: &mut Hooks) {
    // These effects start before Sunt's at the battle mode change.
    h.on_roster_setup.on(2, true, |b| start_costs(b, Landing::Opening));
    h.on_effect_setup.on(0, true, |b| start_timers(b, Landing::Opening));
}

impl Watch {
    fn read(unit: usize, tag: &str, p: &Value) -> Self {
        Self {
            unit,
            tag: tag.into(),
            scale: number(&p["sp_cost_scale"]).unwrap_or(1.),
            minimum: n(&p["sp_cost_min"]).floor(),
            speed: n(&p["attack_speed"]),
        }
    }

    fn slow_mods(&self) -> Value {
        json!({ "aspdPct": self.speed })
    }

    fn install_cost(&self, b: &mut Battle, scope: &shadow::ItemScope) {
        let a = b.actor_mut(self.unit);
        let Some(cost) = a.current_sp_cost() else {
            return;
        };
        if cost > self.minimum && self.scale > 0. && self.scale < 1. {
            // The blackboard integer read floors the float before writing SP.
            let discounted = (cost as f32 * self.scale as f32).floor() as f64;
            a.set_sp_cost(discounted.max(self.minimum));
            let unit = self.unit;
            scope.on_dispose(move |b| b.actor_mut(unit).set_sp_cost(cost));
        }
    }

    fn install_timer(self, b: &mut Battle, scope: &shadow::ItemScope) {
        if self.speed != 0.
            && b.actors()[self.unit]
                .base_sp_cost()
                .is_some_and(|cost| cost > 0.)
        {
            let key = format!("{}:slow", self.tag);
            scope.track(self.unit, &key);
            scope.hold(b, self.unit, move |b, _| {
                let a = &b.actors()[self.unit];
                // Starting a skill reduces attack speed by 25%.
                let on = a.active && a.alive;
                b.hold_own(self.unit, &key, on.then(|| self.slow_mods()));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The watch multiplies attack speed (aspdPct): with +60 from elsewhere the skill-time speed is
    // (100 + 60) x 0.75 = 120, not 100 + 60 - 25 = 135.
    #[test]
    fn watch_slow_is_an_attack_speed_multiplier() {
        let watch = Watch::read(
            0,
            "item:watch",
            &json!({"attack_speed": -0.25, "sp_cost_scale": 0.8}),
        );
        assert_eq!(watch.slow_mods(), json!({"aspdPct": -0.25}));
    }
}
