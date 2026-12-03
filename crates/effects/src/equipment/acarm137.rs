use super::*;
use simcore_engine::engine::{Battle, Buff};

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

fn watches(b: &Battle) -> Vec<Watch> {
    b.player_effect_rosters()
        .flat_map(|(effects, roster)| {
            effects
                .seat_hooks::<Watch>()
                .iter()
                .cloned()
                .map(move |mut watch| {
                    watch.unit += roster.start;
                    watch
                })
        })
        .collect()
}

pub(super) fn install(h: &mut Hooks) {
    h.on_roster_setup.on(0, true, |b| {
        for watch in watches(b) {
            watch.install_cost(b, &shadow::ItemScope::default());
        }
    });
    h.on_effect_setup.on(0, true, |b| {
        for watch in watches(b) {
            watch.install_timer(b, &shadow::ItemScope::default());
        }
    });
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
        let Some(base) = a.base_sp_cost().filter(|v| *v > 0.) else {
            return;
        };
        if self.scale > 0. && self.scale != 1. {
            a.set_sp_cost_multiplier(a.sp_cost_multiplier() * self.scale, None);
            let (unit, scale) = (self.unit, self.scale);
            scope.on_dispose(move |b| {
                let a = b.actor_mut(unit);
                a.set_sp_cost_multiplier(a.sp_cost_multiplier() / scale, None);
            });
        }
        let raw = (base * a.sp_cost_multiplier()).floor();
        if self.minimum > 0. && raw < self.minimum {
            let mut buff = Buff::new(
                &format!("{}:spmin", self.tag),
                json!({"spCostFlat":self.minimum-raw}),
            );
            buff.persist = true;
            scope.buff(b, self.unit, buff);
        }
    }

    fn install_timer(self, b: &mut Battle, scope: &shadow::ItemScope) {
        if self.speed != 0.
            && b.actors()[self.unit]
                .base_sp_cost()
                .is_some_and(|cost| cost > 0.)
        {
            let key = format!("{}:slow", self.tag);
            scope.every(b, self.unit, 0.5, true, move |b, scope| {
                let a = b.actor_mut(self.unit);
                if a.active && a.alive {
                    // acarm137 ON_SKILL_START: AttributeModifierWithBB ATTACK_SPEED MULTIPLIER attack_speed (-0.25).
                    let mut buff = Buff::new(&key, self.slow_mods());
                    buff.left = 0.6;
                    scope.buff(b, self.unit, buff);
                } else {
                    a.remove(&key);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
