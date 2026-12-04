use super::*;
use layer_grant::ids;
use simcore_engine::engine::{Battle, Buff};

#[derive(Debug)]
struct Reader {
    unit: usize,
    key: String,
    bonds: Vec<String>,
    divisor: f64,
    params: Value,
    steps: f64,
    deployment_duration: Option<f64>,
    late: bool,
}

#[derive(Debug, Default)]
struct PendingRefresh(bool);

impl Reader {
    fn steps(&self, layers: &BondLayers) -> f64 {
        let sum: f64 = self.bonds.iter().map(|id| layers.live(id)).sum();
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
    let mut bonds = ids(&ctx.p["bond_id"]);
    // In regulation V3_1_1, stored synergy layers apply even before the bond activates.
    if !ctx.regulation_hotfix {
        bonds.retain(|id| positive_tier(&ctx.player["bonds"][id]) > 0);
    }
    let mut reader = Reader {
        unit: ctx.i,
        key: format!("gar:{}", ctx.id),
        bonds,
        divisor: n(&ctx.p["divide_num"]).max(1.),
        params: ctx.p.clone(),
        steps: 0.,
        late: ctx.late,
        deployment_duration: (ctx.data["traits"][ctx.id]["key"]
            == "act2autochess_gar_eff_attrByBond_add_onstart")
            .then(|| n(&ctx.p["duration"])),
    };
    reader.steps = reader.steps(&effects.layers);
    if reader.steps > 0. && reader.deployment_duration.is_none() {
        ctx.buff(effects, reader.attr_mods(reader.steps));
    }
    if !reader.bonds.is_empty() && (ctx.layer_gains || reader.deployment_duration.is_some()) {
        effects.add_seat_hook(reader);
    }
    Ok(())
}

fn refresh(battle: &mut Battle) {
    battle
        .effects_mut()
        .state
        .get_or_default::<PendingRefresh>()
        .0 = false;
    for seat in 0..battle.player_effect_rosters().count() {
        refresh_seat(battle, seat);
    }
}

fn refresh_seat(battle: &mut Battle, seat: usize) {
    let (effects, roster) = battle.player_effect_roster(seat);
    let start = roster.start;
    let count = effects.seat_hooks::<Reader>().len();
    for index in 0..count {
        let effects = battle.field_effects(seat);
        let reader = &effects.seat_hooks::<Reader>()[index];
        let steps = reader.steps(&effects.layers);
        if steps == reader.steps {
            continue;
        }
        let (unit, key) = (start + reader.unit, reader.key.clone());
        let duration = reader.deployment_duration.and_then(|_| {
            battle.actors()[unit]
                .buffs()
                .iter()
                .find(|b| b.key == key)
                .map(|b| b.left)
        });
        let timed = reader.deployment_duration.is_some();
        let mods = (!timed).then(|| reader.attr_mods(steps));
        battle.field_effects_mut(seat).seat_hooks_mut::<Reader>()[index].steps = steps;
        if timed {
            if let Some(duration) = duration {
                apply_deployment(battle, seat, unit, index, duration);
            }
        } else if steps > 0. {
            let mut buff = Buff::new(&key, Value::Object(mods.unwrap()));
            buff.persist = true;
            battle.actor_mut(unit).put(buff);
        } else {
            battle.actor_mut(unit).remove(&key);
        }
    }
}

fn apply_deployment(b: &mut Battle, seat: usize, unit: usize, index: usize, duration: f64) {
    let Some(reader) = b
        .field_effects(seat)
        .seat_state
        .get::<Vec<Reader>>()
        .and_then(|readers| readers.get(index))
    else {
        return;
    };
    let steps = reader.steps;
    if steps > 0. && duration > 0. {
        let mut buff = Buff::new(
            &reader.key,
            json!({
                "atkFlat": n(&reader.params["atk"]) * steps,
                "hpFlat": n(&reader.params["max_hp"]) * steps,
            }),
        );
        buff.left = duration;
        b.actor_mut(unit).put(buff);
    } else {
        let key = reader.key.clone();
        b.actor_mut(unit).remove(&key);
    }
}

fn deploy(b: &mut Battle, unit: usize, late: bool) {
    let seat = b.field_slot(unit);
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    let count = effects.seat_hooks::<Reader>().len();
    for index in 0..count {
        let effects = b.field_effects_mut(seat);
        if let Some(reader) = effects
            .seat_state
            .get_mut::<Vec<Reader>>()
            .and_then(|readers| readers.get_mut(index))
            && let Some(duration) = reader
                .deployment_duration
                .filter(|_| reader.unit == local && reader.late == late)
        {
            reader.steps = reader.steps(&effects.layers);
            apply_deployment(b, seat, unit, index, duration);
        }
    }
}

pub(super) fn install_late(b: &mut Battle, unit: usize) {
    if b.owner_effects(unit).is_some_and(|(effects, local)| {
        effects
            .seat_hooks::<Reader>()
            .iter()
            .any(|reader| reader.unit == local && reader.deployment_duration.is_some())
    }) {
        b.hooks_mut()
            .on_deploy
            .on_owned(unit, 0, false, |b, unit, _| {
                if b.hook_owner() == Some(unit) {
                    deploy(b, unit, true);
                }
            });
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy
        .on(-1, false, |b, unit, _| deploy(b, unit, false));
    h.on_bond_layer_gain
        .on(0, false, |battle, _, _, _, _, _, _| {
            // installReaders recomputes every active reader on any permanent layer gain.
            if !battle
                .player_effect_rosters()
                .any(|(effects, _)| !effects.seat_hooks::<Reader>().is_empty())
            {
                return;
            }
            let pending = battle
                .effects_mut()
                .state
                .get_or_default::<PendingRefresh>();
            if !pending.0 {
                // installReaders defers recomputation until the layer request has settled.
                pending.0 = true;
                battle.after_effect(0., false, refresh);
            }
        });
}
