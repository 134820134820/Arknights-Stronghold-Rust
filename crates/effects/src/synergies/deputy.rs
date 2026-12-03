use super::*;
use simcore_engine::engine::{Battle, Buff};

#[derive(Debug)]
struct Deputy {
    defense: f64,
    per_layer: f64,
    redeploy: f64,
}

impl Deputy {
    fn modifiers(&self, layers: f64) -> Map<String, Value> {
        let mut mods = modifiers(0., self.defense + self.per_layer * layers, 0.);
        put(&mut mods, "redeployMul", self.redeploy);
        mods
    }
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let p = ctx.p;
    let config = Deputy {
        defense: n(&p["base_def"]),
        per_layer: n(&p["def_per_stack"]),
        redeploy: (1. + n(&p["respawn_time"])).max(0.),
    };
    ctx.buff(effects, config.modifiers(ctx.layers), |_, _| true);
    effects.seat_state.insert(config);
    Ok(())
}

pub(super) fn refresh(battle: &mut Battle, seat: usize) {
    let (effects, roster) = battle.player_effect_roster(seat);
    let Some(config) = effects.seat_state.get::<Deputy>() else {
        return;
    };
    let mods = Value::Object(config.modifiers(effects.layers.live("deputShip")));
    for unit in roster {
        if battle.actors()[unit].is_operator() {
            let mut buff = Buff::new("bond:deputShip", mods.clone());
            buff.persist = true;
            battle.actor_mut(unit).put(buff);
        }
    }
}
