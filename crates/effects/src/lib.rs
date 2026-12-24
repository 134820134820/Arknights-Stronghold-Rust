use serde_json::{Map, Value, json};
use simcore_engine::engine::{Actor, Battle, Buff, hooks::Hooks};
use simcore_engine::unit_content::UnitRow;
use simcore_model::{
    effect_content::*,
    json::{list, number},
};
use std::{borrow::Cow, collections::HashSet, sync::Arc};

macro_rules! register_handlers {
    ($lookup:ident, $table:ident: $handler:ty, $install_hooks:ident; $($module:ident => $key:literal $([$($alias:literal),+])? $(, $metadata:expr)? $(=> $install:ident)?);+ $(;)?) => {
        const $table: &[(&str, $handler)] = &[$(
            ($key, register_handlers!(@handler $module $(, $metadata)?)),
            $($(($alias, $module::apply),)+)?
        )+];

        pub(super) fn $install_hooks(_hooks: &mut Hooks) {
            $($($module::$install(_hooks);)?)*
        }

        fn $lookup(key: &str) -> Option<$handler> {
            $table.iter().find(|(id, _)| *id == key).map(|(_, apply)| *apply)
        }
    };
    (@handler $module:ident) => { $module::apply };
    (@handler $module:ident, $metadata:expr) => { ($metadata, $module::apply) };
}

/// An operator seeking enemy targets must
/// be able to select the enemy on the map.
/// Iberia's splash, the kinetic
/// bombardment and the guard system's
/// attraction share this targeting rule.
fn foe_aoe_candidate(actor: &Actor) -> bool {
    actor.is_selectable_foe()
}

/// A pulse that affects enemies regardless of targetability
/// still requires them to be on the map. The Siracusa pulse,
/// riot gear and the periodic Kazimierz pulse use this rule, including
/// when a struck enemy spreads an effect to its own side.
fn located_enemy(actor: &Actor) -> bool {
    actor.is_enemy() && actor.alive && !actor.is_hidden()
}

/// Bonds and items count an active skill cast when it emits a skill-start
/// event. Passive skills and suppressed events do not qualify.
fn cast_succeeds(skill: &simcore_model::unit_content::SkillContent) -> bool {
    skill.kind != simcore_model::unit_content::SkillKind::Passive && !skill.no_events
}

/// Arcane, Kazimierz, Iberia and Yan share
/// this damage rule. Ordinary hits, splash
/// and damage over time qualify, including
/// arts, true and elemental damage.
/// Additional damage cannot trigger another
/// bonus. Dodged and blocked hits and
/// hits fully absorbed by a shield do not
/// qualify. The simulation assumes full
/// absorption takes effect before the
/// Iberia bonus checks the hit. It also
/// excludes direct HP loss and elemental
/// buildup. Buildup is distinct from the
/// damage a burst deals when the gauge
/// fills. Counting buildup as a new hit
/// could repeatedly trigger the same talent.
fn non_addition_damage(hit: &simcore_engine::engine::DamageEvent) -> bool {
    hit.attack_type != simcore_engine::engine::AttackType::Addition
        && hit.kind != simcore_model::combat::DamageType::Element
        && !hit.tags.iter().any(|tag| {
            matches!(
                *tag,
                "addition" | "hpLoss" | simcore_engine::engine::CANCELLED
            )
        })
}

/// For effects present on the opening roster.
fn has_seat_hooks<T: std::fmt::Debug + 'static>(battle: &Battle) -> bool {
    battle
        .player_effect_rosters()
        .any(|(effects, _)| !effects.seat_hooks::<T>().is_empty())
}

mod choices;
mod equipment;
mod marks;
mod presets;
mod synergies;
mod traits;

pub fn install_hooks(hooks: &mut Hooks) {
    synergies::install_core_timers(hooks);
    synergies::install_hooks(hooks);
    synergies::install_layer_refresh(hooks);
    traits::install_hooks(hooks);
    traits::install_deferred_hooks(hooks);
    equipment::install_hooks(hooks);
    equipment::install_behavior_hooks(hooks);
    presets::install_hooks(hooks);
    hooks.on_effect_setup.on(0, true, |battle| {
        battle.hooks_mut().install_map_unit_deployment();
    });
    marks::install_hooks(hooks);
    marks::chest::install(hooks);
    choices::install_hooks(hooks);
}

/// What an effect's filter reads off a character: its position, whether it is elite, and its record.
struct Character {
    position: &'static str,
    elite: bool,
    definition: Value,
}

/// A bond, strategy, choice or item effect covers every character that passes its filter, and each takes it as
/// it lands. The opening roster lands together (`prepare_player_rows`). A hand piece and a unit preset on the
/// map land alone: each is a roster of one for the same installers, and joins the running seat. A map unit has
/// no bonds, garrisons or items and is not a chess piece, so it is never elite.
pub fn land(
    battle: &mut Battle,
    unit: usize,
    player: &Value,
    input: &Value,
    data: &Value,
    layer_gains: bool,
) -> Result<(), String> {
    use simcore_model::unit_content::DeploymentPosition;
    let actor = &battle.actors()[unit];
    let operator = actor.is_operator();
    let id = s(&input["chessId"]);
    let content = actor.unit_content().expect("a landing character has a kit");
    let position = match content.deployment_position {
        Some(DeploymentPosition::Melee) => "MELEE",
        Some(DeploymentPosition::Ranged) => "RANGED",
        _ => "",
    };
    let mut definition = if operator {
        data["units"][id].clone()
    } else {
        json!({})
    };
    definition["synergies"] = json!(actor.bonds);
    if content.place_on_ranged {
        definition["placeOnRanged"] = json!(true);
    }
    let character = Character {
        position,
        elite: id.ends_with("_b"),
        definition,
    };
    let (effects, local) = battle
        .owner_effects_mut(unit)
        .expect("a landing character has a seat");
    effects.buffs.resize_with(local + 1, Vec::new);
    synergies::land(battle, unit, player, input, data, &character)?;
    if operator {
        traits::install_late(battle, unit, player, input, data, layer_gains)?;
        equipment::land(battle, unit, input, data, &character)?;
    }
    presets::land(battle, unit, player, data, &character)?;
    choices::land(battle, unit);
    Ok(())
}

/// Put an arrival's resolved buffs on it, as the engine does for the opening roster.
fn put_all(battle: &mut Battle, unit: usize, records: Vec<EffectBuff>) {
    for record in records {
        let mut buff = Buff::new(&record.key, record.mods);
        buff.flags = record.flags;
        buff.persist = true;
        battle.actor_mut(unit).put(buff);
    }
}

/// The characters of a seat that such an effect can cover (every profession but tokens and traps), on or off the
/// field: its operators, those that joined from the hand, and the map's own units.
fn seat_characters(battle: &Battle, seat: usize) -> Vec<usize> {
    battle
        .ally_indices()
        .filter(|&i| masked_in(&battle.actors()[i]) && battle.field_slot(i) == seat)
        .collect()
}

fn masked_in(actor: &Actor) -> bool {
    actor.is_operator() || actor.is_map_unit()
}

fn fields(value: &Value) -> impl Iterator<Item = (&String, &Value)> {
    value.as_object().into_iter().flatten()
}

fn s(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn n(value: &Value) -> f64 {
    number(value).unwrap_or_default()
}

fn enabled(value: &Value) -> bool {
    value.as_bool().unwrap_or_else(|| n(value) != 0.0)
}

fn positive_tier(value: &Value) -> i64 {
    if enabled(&value["active"]) {
        n(&value["tier"]).floor().max(1.0) as i64
    } else {
        0
    }
}

fn meets_count(bond: &Value, definition: &Value, count: f64) -> bool {
    count > 0.0
        && (n(&bond["count"]) >= count
            || list(&definition["thresholds"])
                .iter()
                .position(|value| n(value) == count)
                .is_some_and(|index| positive_tier(bond) > index as i64))
}

fn modifiers(atk: f64, def: f64, hp: f64) -> Map<String, Value> {
    [("atkPct", atk), ("defPct", def), ("hpPct", hp)]
        .into_iter()
        .filter(|(_, v)| *v != 0.0)
        .map(|(k, v)| (k.into(), json!(v)))
        .collect()
}

fn put(mods: &mut Map<String, Value>, key: &str, value: f64) {
    mods.insert(key.into(), json!(value));
}

fn push(buffs: &mut Vec<EffectBuff>, key: String, mods: Map<String, Value>) {
    push_with_flags(buffs, key, mods, Value::Null);
}

fn push_with_flags(
    buffs: &mut Vec<EffectBuff>,
    key: String,
    mods: Map<String, Value>,
    flags: Value,
) {
    let incoming = EffectBuff {
        key,
        mods: Value::Object(mods),
        flags,
    };
    if let Some(buff) = buffs.iter_mut().find(|buff| buff.key == incoming.key) {
        *buff = incoming;
    } else {
        buffs.push(incoming);
    }
}

fn unsupported(domain: &str, id: &str) -> String {
    format!("unsupported {domain} {id}")
}

fn params<'a>(buffs: &'a Value, key: &str) -> Option<&'a Value> {
    list(buffs)
        .iter()
        .find(|buff| buff["bbKey"] == key || buff["key"] == key)
        .map(|buff| &buff["p"])
}

/// Resolve domain buffs and hooks in installation order. Unit indices follow the supplied board.
pub fn prepare_player(
    player: &Value,
    data: &Value,
    resolved: &[Value],
    layer_gains: bool,
) -> Result<PlayerEffects, String> {
    prepare_player_rows(
        player,
        data,
        &resolved
            .iter()
            .map(|d| Arc::new(UnitRow::new(d.clone())))
            .collect::<Vec<_>>(),
        layer_gains,
    )
}

/// `prepare_player` over the rows of the roster.
pub fn prepare_player_rows(
    player: &Value,
    data: &Value,
    resolved: &[Arc<UnitRow>],
    layer_gains: bool,
) -> Result<PlayerEffects, String> {
    let units = list(&player["units"]);
    let mut effects = PlayerEffects {
        layers: BondLayers::new(&player["bonds"], layer_gains),
        buffs: units.iter().map(|_| Vec::new()).collect(),
        ..PlayerEffects::default()
    };
    if data.is_null() {
        return Err(unsupported("content data", "missing"));
    }
    if !list(&player["commandReserves"]).is_empty() {
        return Err(unsupported("reserve units", ""));
    }
    if units.len() != resolved.len() {
        return Err(unsupported("content data", "unit count"));
    }
    let mut definitions = Vec::with_capacity(units.len());
    let mut elite = Vec::with_capacity(units.len());
    let mut positions = Vec::with_capacity(units.len());
    for (input, unit) in units.iter().zip(resolved) {
        if input["kind"] == "token" {
            definitions.push(Cow::Borrowed(&Value::Null));
            elite.push(false);
            positions.push("");
            continue;
        }
        let id = s(&input["chessId"]);
        let definition = &data["units"][id];
        if definition.is_null() || unit.definition.is_null() {
            return Err(unsupported("unit effect definition", id));
        }
        let mut row = match &unit.bonds {
            Some(bonds) if !list(&definition["synergies"]).iter().eq(bonds) => {
                let mut row = definition.clone();
                row["synergies"] = json!(bonds);
                Cow::Owned(row)
            }
            _ => Cow::Borrowed(definition),
        };
        if unit.place_on_ranged && row["placeOnRanged"] != true {
            row.to_mut()["placeOnRanged"] = Value::Bool(true);
        }
        definitions.push(row);
        elite.push(unit.golden || id.ends_with("_b"));
        positions.push(
            unit.position
                .as_deref()
                .unwrap_or(s(&definition["position"])),
        );
    }
    let definitions: Vec<_> = definitions.iter().map(Cow::as_ref).collect();
    traits::opening_temp_layers(player, &definitions, data, layer_gains, &mut effects);
    synergies::install(player, data, &positions, &elite, &definitions, &mut effects)?;
    traits::install(player, &definitions, data, layer_gains, &mut effects)?;
    equipment::install(
        units.iter().zip(&positions).enumerate().map(|(i, (input, position))| (i, input, *position)),
        data,
        &mut effects,
    )?;
    presets::install(player, data, &elite, &definitions, &mut effects)?;
    choices::prepare(player, data, &mut effects)?;
    effects
        .hooks_mut::<ReviveOnExit>()
        .sort_by_key(|hook| std::cmp::Reverse(hook.priority()));
    Ok(effects)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_buffs_preserve_domain_and_copies_order() {
        let player = json!({
            "bonds": {"steadShip":{"active":true,"tier":1,"layers":2}},
            "units":[{"chessId":"unit","items":["gear","gear"]}],
            "commandEffectId":"preset",
        });
        let data = json!({
            "units":{"unit":{"traits":["trait"]}},
            "synergies":{"steadShip":{"buffs":[{"key":"env_gbuff_new","p":{"base_max_hp":0.25,"max_hp_per_stack":0.012}}]}},
            "traits":{"trait":{"active":true,"key":"GAIN_BUFF","params":{"atk":1.2}}},
            "equipment":{"gear":{"active":true,"buffs":[{"bbKey":"attr_common_global_buff","p":{"atk":0.3}}]}},
            "effects":{"preset":[{"bbKey":"attr_common_global_buff","p":{"atk":0.15}}]},
        });
        let buffs = prepare_player(&player, &data, &[json!({})], true).unwrap();
        let buffs = &buffs.buffs[0];
        assert_eq!(
            buffs.iter().map(|b| b.key.as_str()).collect::<Vec<_>>(),
            [
                "bond:steadShip",
                "gar:trait",
                "item:gear:stat:attr_common_global_buff",
                "item:gear#1:stat:attr_common_global_buff",
                "band::attributes",
            ]
        );
        assert_eq!(buffs[0].mods["hpPct"], json!(0.25 + 0.012 * 2.0));
        assert_eq!(buffs[1].mods, json!({"atkMul":1.2}));
    }

    #[test]
    fn precision_counts_morph_pairing_as_own_membership() {
        let mut player = json!({
            "units": [
                {"chessId":"melee","items":["morph","scope"]},
                {"chessId":"melee","items":["scope"]},
                {"chessId":"ranged"}
            ],
            "bonds": {"preciShip":{"active":true,"tier":1,"layers":2}}
        });
        let data = json!({
            "units": {"melee":{"position":"MELEE"},"ranged":{"position":"RANGED"}},
            "equipment": {
                "morph":{"membership_source":true},
                "scope":{"membership_bonus":"preciShip"}
            },
            "synergies":{"preciShip":{"buffs":[{"key":"env_gbuff_new","p":{
                "base_atk":0.1,"atk_per_stack":0.012,"power_def_penetrate":0.3
            }}]}}
        });
        let resolved = [json!({}), json!({}), json!({})];
        let modifiers = |player: &Value| prepare_player(player, &data, &resolved, true);
        let tier_one = modifiers(&player).unwrap();
        assert_eq!(
            tier_one.buffs[0][0].mods,
            json!({"atkPct":0.1 + 0.012 * 2.})
        );
        assert!(tier_one.buffs[1..].iter().all(Vec::is_empty));

        player["bonds"]["preciShip"]["tier"] = json!(2);
        let tier_two = modifiers(&player).unwrap();
        assert_eq!(tier_two.buffs[0][0].mods["defIgnorePct"], json!(0.3));
        assert!(tier_two.buffs[1].is_empty());
        assert_eq!(tier_two.buffs[2][0], tier_two.buffs[0][0]);
    }

    #[test]
    fn swift_refunds_skill_points_to_the_morph_member() {
        let player = json!({
            "units": [
                {"chessId":"unit","items":["morph","ration"]},
                {"chessId":"unit","items":["ration"]}
            ],
            "bonds":{"swiftShip":{"active":true,"tier":1}}
        });
        let data = json!({
            "units":{"unit":{}},
            "equipment":{
                "morph":{"membership_source":true},
                "ration":{"membership_bonus":"swiftShip"}
            },
            "synergies":{"swiftShip":{"buffs":[{"key":"env_gbuff_new","p":{
                "base_prob":1,"normal_sp":12
            }}]}}
        });
        let effects = prepare_player(&player, &data, &[json!({}), json!({})], true).unwrap();
        let swift = effects.seat_state.get::<SkillEndSp>().unwrap();
        let mut rng = simcore_model::rng::Rng::new(7);
        assert_eq!(swift.on_skill_end(1, 0., &mut rng), [0., 0.]);
        assert_eq!(rng.0, 7);
        assert_eq!(swift.on_skill_end(0, 0., &mut rng), [12., 0.]);
        assert_ne!(rng.0, 7);
    }

    #[test]
    fn lethania_attack_buff_covers_morph_and_active_harmony_members() {
        let player = json!({
            "units": [
                {"chessId":"outsider","items":["morph","drum"]},
                {"chessId":"harmony"},
                {"chessId":"outsider","items":["drum"]}
            ],
            "bonds": {
                "lethaniaShip":{"active":true,"tier":1,"layers":2},
                "maniShip":{"active":true,"tier":1}
            }
        });
        let data = json!({
            "units": {"outsider":{},"harmony":{"synergies":["maniShip"]}},
            "equipment":{
                "morph":{"membership_source":true},
                "drum":{"membership_bonus":"lethaniaShip"}
            },
            "synergies":{"lethaniaShip":{"core":true,"buffs":[{
                "key":"env_gbuff_new","bbKey":"act3autochess_bond_eff_lethania",
                "p":{"atk_base":0.3,"atk_per_stack":0.01}
            }]}}
        });
        let resolved = [json!({}), json!({}), json!({})];
        let effects = prepare_player(&player, &data, &resolved, true).unwrap();
        assert_eq!(effects.buffs[0][0].mods, json!({"atkPct":0.3 + 0.01 * 2.}));
        assert_eq!(effects.buffs[1], effects.buffs[0]);
        assert!(effects.buffs[2].is_empty());
    }

    #[test]
    fn steadfast_damage_share_includes_its_morph_member() {
        let player = json!({
            "units": [
                {"chessId":"unit","items":["morph","mark"]},
                {"chessId":"unit","items":["mark"]}
            ],
            "bonds":{"steadShip":{"active":true,"tier":2}}
        });
        let data = json!({
            "units":{"unit":{}},
            "equipment":{
                "morph":{"membership_source":true},
                "mark":{"membership_bonus":"steadShip"}
            },
            "synergies":{"steadShip":{"buffs":[{"key":"env_gbuff_new","p":{
                "damage_resistance":0.4
            }}]}}
        });
        let effects = prepare_player(&player, &data, &[json!({}), json!({})], true).unwrap();
        let share = effects.state.get::<DamageShare>().unwrap();
        assert_eq!(share.members, [true, false]);
        assert_eq!(share.ratio, 0.4);
    }

    // Opening temporary layers count immediately. For example, four fixed Ursus
    // layers plus four temporary layers from 烈夏 give eight effective layers.
    #[test]
    fn temp_layer_class_opening_temp_layers_count_in_the_bond_read() {
        let player = json!({
            "units": [{"chessId": "member"}],
            "bonds": {"ursusShip": {"active": true, "tier": 1, "count": 3, "layers": 4}}
        });
        let data = json!({
            "units": {"member": {"traits": ["temp"], "synergies": ["ursusShip"]}},
            "synergies": {"ursusShip": {"thresholds": [2,6], "buffs": [{
                "key": "env_gbuff_new", "p": {"atk_base":0.35,"atk_per_stack":0.0075,
                    "power_bond_char_cnt": 6, "damage_one_minus_base":0.15,"damage_one_minus_per_stack":0.0005}
            }]}},
            "traits": {"temp": {"active":true,"key":"act3autochess_gar_event_battlestart", "params": {
                "bond_add_as_tmp":1,"garrison_type":"garrison_add_bond","bond_type":"bond_by_id",
                "bond_add_type":"by_count","bond_add_count":4,"bond_id":"ursusShip"
            }}}
        });
        let effects = prepare_player(&player, &data, &[json!({})], true).unwrap();
        assert_eq!(effects.layers.temp("ursusShip"), 4.0);
        assert_eq!(effects.layers.fixed("ursusShip"), 4.0);
        assert_eq!(effects.layers.live("ursusShip"), 8.0);
        assert_eq!(
            effects.buffs[0][0].mods["atkPct"],
            json!(0.35 + 0.0075 * 8.0)
        );
        // Without layer gains (leader and 联防 battles) the opening grant does not happen.
        let effects = prepare_player(&player, &data, &[json!({})], false).unwrap();
        assert_eq!(effects.layers.live("ursusShip"), 4.0);
    }
}
