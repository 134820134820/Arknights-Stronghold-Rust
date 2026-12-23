use super::*;
use simcore_engine::engine::{Battle, Buff};

const BOND: &str = "preciShip";
const KEY: &str = "bond:preciShip";

#[derive(Debug)]
struct Precision {
    recipients: Vec<usize>,
    base: f64,
    per_layer: f64,
    penetration: Option<(f64, f64)>,
}

impl Precision {
    fn mods(&self, layers: f64) -> Map<String, Value> {
        let mut mods = modifiers(self.base + self.per_layer * layers, 0., 0.);
        if let Some((physical, arts)) = self.penetration {
            put(&mut mods, "defIgnorePct", physical);
            put(&mut mods, "resIgnorePct", arts);
        }
        mods
    }
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Precision>()?.recipients)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let wide = ctx.tier >= 2;
    if wide && n(&ctx.p["silence"]) > 0. {
        return Err(unsupported("synergy trigger", BOND));
    }
    let recipients = ctx
        .definitions
        .iter()
        .enumerate()
        // The wide form covers every unit that may stand on ranged tiles, wherever it stands: ranged and ALL
        // positions, and melee operators with placeOnRanged.
        .filter(|&(i, unit)| {
            !unit.is_null()
                && (ctx.member(unit)
                    || wide
                        && (matches!(ctx.positions[i], "RANGED" | "ALL") || unit["placeOnRanged"] == true))
        })
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    if recipients.is_empty() {
        return Ok(());
    }
    let precision = Precision {
        recipients,
        base: n(&ctx.p["base_atk"]),
        per_layer: n(&ctx.p["atk_per_stack"]),
        penetration: wide.then(|| {
            (
                n(&ctx.p["power_def_penetrate"]),
                n(&ctx.p["power_magic_resist_penetrate"]),
            )
        }),
    };
    let mods = precision.mods(ctx.layers);
    for &i in &precision.recipients {
        push(&mut effects.buffs[i], KEY.into(), mods.clone());
    }
    effects.seat_state.insert(precision);
    Ok(())
}

pub(super) fn refresh(battle: &mut Battle, seat: usize) {
    let (effects, roster) = battle.player_effect_roster(seat);
    let layers = effects.layers.live(BOND);
    let Some(precision) = effects.seat_state.get::<Precision>() else {
        return;
    };
    let mods = Value::Object(precision.mods(layers));
    for i in precision.recipients.clone() {
        let mut buff = Buff::new(KEY, mods.clone());
        buff.persist = true;
        battle.actor_mut(roster.start + i).put(buff);
    }
}
