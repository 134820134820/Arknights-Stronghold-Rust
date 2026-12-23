// Attribute bonuses that scale with a bond's layers. The stack count is computed only once, when the
// buff is applied.
use super::*;
use layer_grant::ids;
use simcore_engine::engine::{Battle, Buff};

#[derive(Debug)]
struct Reader {
    unit: usize,
    key: String,
    // Bond id and the temporary layers prepaid for battle start (e.g. Leto).
    bonds: Vec<(String, f64)>,
    divisor: f64,
    params: Value,
    deployment_duration: Option<f64>,
    late: bool,
}

impl Reader {
    fn steps(&self, layers: &BondLayers, initial: bool) -> f64 {
        let sum: f64 = self
            .bonds
            .iter()
            .map(|(id, pending)| {
                layers.live_excluding_temp(id, if initial { *pending } else { 0. })
            })
            .sum();
        (sum / self.divisor).floor()
    }

    fn attr_mods(&self, steps: f64) -> Map<String, Value> {
        let p = &self.params;
        let mut mods = modifiers(
            n(&p["atk"]) * steps,
            n(&p["def"]) * steps,
            n(&p["max_hp"]) * steps,
        );
        for (field, attr) in [
            ("attack_speed", "aspd"),
            ("hp_recovery_per_sec", "hpRegen"),
            ("sp_recovery_per_sec", "spRecoveryFlat"),
        ] {
            let value = n(&p[field]);
            if value != 0.0 {
                put(&mut mods, attr, value * steps);
            }
        }
        mods
    }
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let bonds = ids(&ctx.p["bond_id"]);
    // Stored layers count even when the bond is inactive.
    // Only Leto adds temporary layers before battle, and opening_temp_layers
    // runs before garrisons are installed. This makes temp minus carried a
    // one-time snapshot of Leto's grant, due after all initial births.
    // Later post-born grants (e.g. Hellagur's) must stay visible to later drops.
    let bonds = bonds
        .into_iter()
        .map(|id| {
            let carried = n(&ctx.player["bonds"][&id]["tempLayers"]).floor().max(0.);
            let pending = (effects.layers.temp(&id) - carried).max(0.);
            (id, pending)
        })
        .collect();
    let reader = Reader {
        unit: ctx.i,
        key: format!("gar:{}", ctx.id),
        bonds,
        divisor: n(&ctx.p["divide_num"]).max(1.),
        params: ctx.p.clone(),
        late: ctx.late,
        deployment_duration: (ctx.data["traits"][ctx.id]["key"]
            == "act2autochess_gar_eff_attrByBond_add_onstart")
            .then(|| n(&ctx.p["duration"])),
    };
    if !reader.bonds.is_empty() {
        effects.add_seat_hook(reader);
    }
    Ok(())
}

// A deployed unit's buffs start before its own deployment effects can add layers,
// so only earlier deployments have contributed.
fn deploy(b: &mut Battle, unit: usize, late: bool, initial: bool) {
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let seat = b.field_slot(unit);
    for index in 0..effects.seat_hooks::<Reader>().len() {
        let effects = b.field_effects(seat);
        let reader = &effects.seat_hooks::<Reader>()[index];
        if reader.unit != local || reader.late != late {
            continue;
        }
        let steps = reader.steps(&effects.layers, initial);
        if steps <= 0. || reader.deployment_duration.is_some_and(|d| d <= 0.) {
            let key = reader.key.clone();
            b.actor_mut(unit).remove(&key);
            continue;
        }
        let buff = if let Some(duration) = reader.deployment_duration {
            let mut buff = Buff::new(
                &reader.key,
                json!({
                    "atkFlat": n(&reader.params["atk"]) * steps,
                    "hpFlat": n(&reader.params["max_hp"]) * steps,
                }),
            );
            buff.left = duration;
            buff
        } else {
            Buff::new(&reader.key, Value::Object(reader.attr_mods(steps)))
        };
        b.actor_mut(unit).put(buff);
    }
}

pub(super) fn install_late(b: &mut Battle, unit: usize) {
    if b.owner_effects(unit).is_some_and(|(effects, local)| {
        effects
            .seat_hooks::<Reader>()
            .iter()
            .any(|reader| reader.unit == local && reader.late)
    }) {
        b.hooks_mut()
            .on_deploy
            .on_owned(unit, 100, false, |b, unit, _| {
                if b.hook_owner() == Some(unit) {
                    deploy(b, unit, true, false);
                }
            });
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(100, false, |b, unit, initial| {
        deploy(b, unit, false, initial)
    });
}
