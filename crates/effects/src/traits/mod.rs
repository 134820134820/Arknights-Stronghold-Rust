use super::*;

struct Context<'a> {
    player: &'a Value,
    data: &'a Value,
    p: &'a Value,
    input: &'a Value,
    payload: bool,
    id: &'a str,
    i: usize,
    layer_gains: bool,
    regulation_hotfix: bool,
    late: bool,
}

impl Context<'_> {
    fn buff(&self, effects: &mut PlayerEffects, mods: Map<String, Value>) {
        push(&mut effects.buffs[self.i], format!("gar:{}", self.id), mods);
    }
}

mod layer_grant;
use layer_grant::{Grant, LayerGrant};

#[derive(Clone, Debug)]
enum DamageGarrison {
    Cold { unit: usize, duration: f64 },
    Slow(gain_buff::BondSlow),
}

fn register_damage_garrisons(
    battle: &mut simcore_engine::engine::Battle,
    rules: Vec<(usize, usize, DamageGarrison)>,
) {
    let cold_first = matches!(rules.first(), Some((_, _, DamageGarrison::Cold { .. })));
    let mut cold = Vec::new();
    let mut slow = Vec::new();
    for (seat, start, rule) in rules {
        match rule {
            DamageGarrison::Cold { unit, duration } => {
                cold.push(ColdOnDamage::first(start + unit, duration));
            }
            DamageGarrison::Slow(rule) => slow.push((seat, start, rule)),
        }
    }
    // JS dispatches same-key groups in order of their first appearance in the starting roster.
    if cold_first {
        first_damage_cold::register(battle, cold);
        gain_buff::register_slow(battle, slow);
    } else {
        gain_buff::register_slow(battle, slow);
        first_damage_cold::register(battle, cold);
    }
}

const AROUND_8: &[[i32; 2]] = &[
    [-1, -1],
    [-1, 0],
    [-1, 1],
    [0, -1],
    [0, 1],
    [1, -1],
    [1, 0],
    [1, 1],
];

type Handler = fn(&Context<'_>, &mut PlayerEffects) -> bool;

include!(concat!(env!("OUT_DIR"), "/traits.rs"));

type Deferred = fn(&Context<'_>, &mut PlayerEffects) -> Result<(), String>;

/// Battle-start temporary layers, before any bond reads its opening count.
pub(super) fn opening_temp_layers(
    player: &Value,
    definitions: &[&Value],
    data: &Value,
    layer_gains: bool,
    effects: &mut PlayerEffects,
) {
    start_layers::opening_temp_layers(player, definitions, data, layer_gains, effects);
}

pub(super) fn install(
    player: &Value,
    definitions: &[&Value],
    data: &Value,
    layer_gains: bool,
    regulation_hotfix: bool,
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    let units = list(&player["units"])
        .iter()
        .zip(definitions)
        .enumerate()
        .map(|(i, (input, definition))| (i, input, *definition));
    install_instances(
        player,
        data,
        layer_gains,
        regulation_hotfix,
        false,
        units,
        effects,
    )
}

pub(super) fn install_late(
    battle: &mut simcore_engine::engine::Battle,
    unit: usize,
    player: &Value,
    input: &Value,
    data: &Value,
    layer_gains: bool,
) -> Result<(), String> {
    let definition = &data["units"][s(&input["chessId"])];
    gain_buff::inherit_bench_cuts(battle, unit);
    let seat = battle.field_slot(unit);
    let regulation_hotfix = battle.uses_regulation_hotfix();
    let (effects, local) = battle
        .owner_effects_mut(unit)
        .expect("bench actor has a seat");
    effects.buffs.resize_with(local + 1, Vec::new);
    let first_damage = effects.seat_hooks::<DamageGarrison>().len();
    install_instances(
        player,
        data,
        layer_gains,
        regulation_hotfix,
        true,
        [(local, input, definition)],
        effects,
    )?;
    let damage = effects.seat_hooks::<DamageGarrison>()[first_damage..]
        .iter()
        .cloned()
        .map(|rule| (seat, unit - local, rule))
        .collect();
    let buffs = std::mem::take(&mut effects.buffs[local]);
    for record in buffs {
        let mut buff = simcore_engine::engine::Buff::new(&record.key, record.mods);
        buff.flags = record.flags;
        buff.persist = true;
        battle.actor_mut(unit).put(buff);
    }
    // dispatchInstallers registers this batch after the arriving operator's kit.
    register_damage_garrisons(battle, damage);
    deploy_layers::install_late(battle, unit);
    add_bond::install_late(battle, unit);
    death_layers::install_late(battle, unit);
    reserve_summon::install_late(battle, unit);
    // Layer-cap garrisons take effect only when
    // battle starts. Deploying their carrier
    // later leaves the current cap in place.
    attributes_by_synergy::install_late(battle, unit);
    Ok(())
}

fn install_instances<'a>(
    player: &'a Value,
    data: &'a Value,
    layer_gains: bool,
    regulation_hotfix: bool,
    late: bool,
    units: impl IntoIterator<Item = (usize, &'a Value, &'a Value)>,
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    let mut seen = HashSet::new();
    let mut by_key: Vec<(&str, Vec<Context<'a>>)> = Vec::new();
    let mut layer_readers = Vec::new();
    for (i, input, unit) in units {
        let trait_ids = list(&unit["traits"]);
        for trait_id in trait_ids {
            let id = s(trait_id);
            let record = &data["traits"][id];
            if record.is_null() {
                return Err(unsupported("trait record", id));
            }
            if !enabled(&record["active"]) || !seen.insert((i, id)) {
                continue;
            }
            let p = &record["params"];
            let key = s(&record["key"]);
            if late && key == "ADD_BOND" {
                continue;
            }
            let payload = trait_ids.iter().any(|other| {
                let parent = &data["traits"][s(other)];
                enabled(&parent["active"])
                    && parent["params"]["garrison_trigger_buff_garrison_key"] == id
            });
            let ctx = Context {
                player,
                data,
                p,
                input,
                payload,
                id,
                i,
                layer_gains,
                regulation_hotfix,
                late,
            };
            if let Some((_, instances)) = by_key.iter_mut().find(|(current, _)| *current == key) {
                instances.push(ctx);
            } else {
                by_key.push((key, vec![ctx]));
            }
        }
    }
    // dispatchInstallers keeps effect groups in first roster occurrence order.
    if !late
        && let Some(order) = by_key.iter().find_map(|(key, _)| match *key {
            "act2autochess_gar_event_onstart" => Some(deploy_layers::OpeningOrder::Own),
            "act3autochess_gar_event_onstart_inrange" => Some(deploy_layers::OpeningOrder::InRange),
            _ => None,
        })
    {
        effects.seat_state.insert(order);
    }
    for (key, instances) in by_key {
        for ctx in instances {
            let (id, p) = (ctx.id, ctx.p);
            if let Some(handler) = deferred(key) {
                layer_readers.push((handler, ctx));
                continue;
            }
            if lookup(key).is_some_and(|handler| handler(&ctx, effects)) {
                continue;
            }
            if !match key {
                ""
                | "NONE"
                | "act3autochess_gar_effect_addsp_inrange"
                | "act3autochess_gar_effect_minus_respawn" => true,
                "ADD_BOND" if p["give_garrison_id"].is_null() && p["give_garrion_id"].is_null() => {
                    true
                }
                "act1autochess_gar_event_useskill"
                | "act1autochess_gar_event_selfkillenemy"
                | "act1autochess_gar_event_selfdead"
                | "act2autochess_gar_event_onstart"
                | "act1autochess_gar_event_enemykilled_inrange"
                | "act3autochess_gar_event_onstart_inrange"
                | "act3autochess_gar_event_battlestart"
                    if s(&p["garrison_type"]) == "garrison_add_bond"
                        && (!layer_gains
                            || (s(&p["bond_type"]) == "bond_by_id"
                                && !s(&p["bond_id"]).split(',').any(|bond| {
                                    positive_tier(&player["bonds"][bond.trim()]) > 0
                                }))) =>
                {
                    true
                }
                _ => false,
            } {
                return Err(unsupported("battle trait", id));
            }
        }
    }
    for (handler, ctx) in layer_readers {
        handler(&ctx, effects)?;
    }
    Ok(())
}
