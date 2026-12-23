use super::*;
use simcore_engine::engine::{Battle, Buff};

const BOND: &str = "steadShip";
const BUFF: &str = "bond:steadShip";

#[derive(Debug)]
struct Steadfast {
    base_hp: f64,
    hp_per_layer: f64,
}

impl Steadfast {
    fn mods(&self, layers: f64) -> Map<String, Value> {
        modifiers(0., 0., self.base_hp + self.hp_per_layer * layers)
    }
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let Context {
        p,
        layers,
        tier,
        definitions,
        ..
    } = *ctx;
    if tier >= 2 {
        let thorns = (!p["base_damage_value"].is_null() || !p["damage_value_per_stack"].is_null())
            .then(|| Thorns {
                layer_key: BOND,
                base_damage: n(&p["base_damage_value"]),
                damage_per_layer: n(&p["damage_value_per_stack"]),
                last_at: vec![f64::NEG_INFINITY; definitions.len()],
                spacing: n(&p["cd_duration"]),
                fragile: number(&p["damage_scale"])
                    .map(|v| (number(&p["weak[limit]"]).unwrap_or(5.0), 1.0 + (v - 1.0))),
            });
        effects.state.insert(DamageShare {
            members: definitions.iter().map(|unit| ctx.member(unit)).collect(),
            ratio: n(&p["damage_resistance"]).clamp(0.0, 1.0),
            thorns,
        });
    }
    let steadfast = Steadfast {
        base_hp: n(&p["base_max_hp"]),
        hp_per_layer: n(&p["max_hp_per_stack"]),
    };
    ctx.buff(effects, steadfast.mods(layers), |_, _| true);
    // Map medics deploy after roster setup, even with layer gains disabled.
    effects.seat_state.insert(steadfast);
    Ok(())
}

fn apply_hp(b: &mut Battle, i: usize, mods: &Value) {
    let mut buff = Buff::new(BUFF, mods.clone());
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        if !b.actors()[i].is_map_unit() {
            return;
        }
        let (effects, _) = b.player_effect_roster(b.field_slot(i));
        if let Some(steadfast) = effects.seat_state.get::<Steadfast>() {
            let mods = Value::Object(steadfast.mods(effects.layers.live(BOND)));
            apply_hp(b, i, &mods);
        }
    });
}

// Replace the persistent buff and preserve the HP ratio.
pub(super) fn refresh(b: &mut Battle, seat: usize) {
    let effects = b.field_effects(seat);
    let Some(steadfast) = effects.seat_state.get::<Steadfast>() else {
        return;
    };
    let layers = effects.layers.live(BOND);
    let mods = Value::Object(steadfast.mods(layers));
    for i in seat_operators(b, seat) {
        apply_hp(b, i, &mods);
    }
    for i in 0..b.actors().len() {
        if b.actors()[i].is_map_unit() && b.field_slot(i) == seat {
            apply_hp(b, i, &mods);
        }
    }
}
