use super::*;
use simcore_engine::engine::{Battle, Buff};

#[derive(Clone, Debug)]
struct Bonds {
    unit: usize,
    key: String,
    atk: f64,
    hp: f64,
    cap: usize,
}

pub(super) fn apply(i: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    if let Some(effect) = Bonds::read(i, tag, p) {
        effects.add_seat_hook(effect);
    }
}

pub(super) fn lend(b: &mut Battle, unit: usize, tag: &str, p: &Value, scope: &shadow::ItemScope) {
    if let Some(effect) = Bonds::read(unit, tag, p) {
        effect.start(b, scope);
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |battle| {
        let effects: Vec<_> = battle
            .player_effect_rosters()
            .flat_map(|(effects, roster)| {
                effects
                    .seat_state
                    .get::<Vec<Bonds>>()
                    .into_iter()
                    .flatten()
                    .cloned()
                    .map(move |mut effect| {
                        effect.unit += roster.start;
                        effect
                    })
            })
            .collect();
        for effect in effects {
            effect.start(battle, &shadow::ItemScope::default());
        }
    });
}

impl Bonds {
    fn read(unit: usize, tag: &str, p: &Value) -> Option<Self> {
        let (atk, hp) = (n(&p["atk"]), n(&p["hp"]));
        (atk != 0. || hp != 0.).then_some(Self {
            unit,
            key: format!("{tag}:bonds"),
            atk,
            hp,
            cap: number(&p["max_layer"]).unwrap_or(8.).floor().max(0.) as usize,
        })
    }

    fn start(self, battle: &mut Battle, scope: &shadow::ItemScope) {
        scope.every(battle, self.unit, 0.5, true, move |battle, scope| {
            let count = battle
                .owner_effects(self.unit)
                .map_or(0, |(effects, _)| effects.layers.active_count())
                .min(self.cap) as f64;
            if count > 0. {
                let mods = modifiers(self.atk * count, 0., self.hp * count);
                let mut buff = Buff::new(&self.key, Value::Object(mods));
                buff.persist = true;
                scope.buff(battle, self.unit, buff);
            } else {
                battle.actor_mut(self.unit).remove(&self.key);
            }
        });
    }
}
