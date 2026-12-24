// Stage map presets keep their own aliases, tiles and initial visibility.
use super::*;
use simcore_model::effect_content::{map_grant, preset_rows};
use std::collections::BTreeMap;

#[derive(Debug)]
struct MapUnit {
    tile: Tile,
    dir: String,
    owner: usize,
    content: Rc<UnitContent>,
    name: Value,
}

pub(super) fn prepare(
    state: &mut ContentState,
    load_unit: LoadUnit,
    players: &[Value],
    data: &FieldRows,
    effects: &Value,
    field: &TeamField,
    grid: &Grid,
) -> SimResult<()> {
    let stage_slots = list(&data.stage["mapChars"]);
    let held = stage_slots
        .iter()
        .filter_map(|slot| tile(&slot["pos"]).ok())
        .collect();
    state.insert(token_content::MapSlots(held));

    let count_at = |source: &Value| source["goldenChess"].as_u64().unwrap_or_default();
    let mut commands = BTreeMap::new();
    let mut global_lists = Vec::new();
    for player in players {
        let info = &player["contentInfo"];
        for source in list(&info["mapCommands"]) {
            let seat = source["seat"].as_u64().ok_or("missing map command seat")?;
            commands.insert(
                seat,
                (
                    count_at(source),
                    scene_rows(source, effects)?,
                    text(&source["bandId"]),
                    text(&source["effectId"]),
                ),
            );
        }
        let global = list(&info["globalMapEffects"]);
        if !global.is_empty() && !global_lists.contains(&global) {
            global_lists.push(global);
        }
    }
    let mut participants = BTreeMap::new();
    for (index, player) in players.iter().enumerate() {
        let seat = player["seat"].as_u64().unwrap_or(index as u64);
        let golden = list(&player["units"])
            .iter()
            .zip(data.units.get(index).into_iter().flatten())
            .filter(|(piece, row)| {
                piece["kind"] == "chess"
                    && (row.golden
                        || row.definition["id"]
                            .as_str()
                            .is_some_and(|id| id.ends_with("_b")))
            })
            .count() as u64;
        participants.insert(seat, golden);
        commands.insert(
            seat,
            (
                golden,
                preset_rows(player, effects)?,
                text(&player["bandId"]),
                text(&player["commandEffectId"]),
            ),
        );
    }

    let mut visibility: BTreeMap<&str, bool> = stage_slots
        .iter()
        .filter_map(|slot| Some((slot["alias"].as_str()?, slot["hidden"] != true)))
        .collect();
    let mut apply = |rows: &[Value], golden: u64, band: &str, effect: &str| -> SimResult<()> {
        for row in rows {
            let grant = map_grant(row, effects).map_err(|error| format!(
                "unsupported preset map effect (bandId={band}, commandEffectId={effect}): {error}"
            ))?;
            if let Some(grant) = grant.filter(|grant| grant.applies(golden)) {
                for (alias, visible) in grant.aliases {
                    if let Some(current) = visibility.get_mut(alias) {
                        *current = visible;
                    }
                }
            }
        }
        Ok(())
    };
    for (golden, rows, band, effect) in commands.into_values() {
        apply(rows, golden, band, effect)?;
    }
    for source in global_lists.into_iter().flatten() {
        let golden = source["seat"]
            .as_u64()
            .and_then(|seat| participants.get(&seat).copied())
            .unwrap_or_else(|| count_at(source));
        apply(
            scene_rows(source, effects)?,
            golden,
            text(&source["bandId"]),
            text(&source["effectId"]),
        )?;
    }

    let mut deployments = Vec::new();
    let mut units = BTreeMap::new();
    for slot in stage_slots {
        let alias = text(&slot["alias"]);
        if visibility.get(alias) != Some(&true) {
            continue;
        }
        let tile = tile(&slot["pos"])?;
        if !grid.combat_tile(tile) {
            continue;
        }
        let mut sides = field
            .players
            .iter()
            .enumerate()
            .filter(|(_, player)| player.on_board(tile));
        let side = if alias.ends_with("_multi_only") {
            (field.players.len() > 1)
                .then(|| sides.next_back())
                .flatten()
        } else {
            sides.next()
        };
        let Some((owner, _)) = side else { continue };
        let id = text(&slot["key"]);
        if alias.split_once('#').is_none_or(|(unit, _)| unit != id) {
            return Err(format!("map preset {alias} does not match unit {id}"));
        }
        let content = match units.entry(id) {
            std::collections::btree_map::Entry::Occupied(entry) => Rc::clone(entry.get()),
            std::collections::btree_map::Entry::Vacant(entry) => {
                Rc::clone(entry.insert(prepare_map_unit(id, load_unit, effects)?))
            }
        };
        deployments.push(MapUnit {
            tile,
            dir: slot["dir"].as_str().unwrap_or("RIGHT").into(),
            owner,
            content,
            name: effects["mapUnits"][id]["name"].clone(),
        });
    }
    state.insert(deployments);
    Ok(())
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn scene_rows<'a>(source: &Value, effects: &'a Value) -> SimResult<&'a [Value]> {
    let id = text(&source["effectId"]);
    effects["effects"][id]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| {
            format!(
                "unsupported map effect record (seat={}, bandId={}, effectId={id})",
                source["seat"],
                text(&source["bandId"])
            )
        })
}

fn prepare_map_unit(id: &str, load_unit: LoadUnit, effects: &Value) -> SimResult<Rc<UnitContent>> {
    let raw = &effects["mapUnits"][id];
    if !raw.is_object() {
        return Err(format!("unsupported map character {id}"));
    }
    let mut content = load_unit(&UnitRow::new(raw.clone()).record(), "map")?;
    for (i, t) in list(&raw["talents"]).iter().enumerate() {
        if let Some(m) = raw["statTalents"][i].as_object() {
            content.talents.push(Talent::Permanent {
                key: format!("talent:{}", t["name"].as_str().unwrap_or("stat")),
                mods: m
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
                    .collect(),
            });
        }
    }
    Ok(Rc::new(content))
}

/// The seats that will take the map's units, one entry per unit.
pub(super) fn owners(state: &ContentState) -> impl Iterator<Item = usize> + '_ {
    state.get::<Vec<MapUnit>>().into_iter().flatten().map(|map| map.owner)
}

impl hooks::Hooks {
    /// Map visibility has already been evaluated against the opening board snapshot.
    pub fn install_map_unit_deployment(&mut self) {
        self.on_battle_start.on(0, true, Battle::deploy_map_units);
    }
}

impl Battle {
    fn deploy_map_units(&mut self) {
        let Some(deployments) = self.content.get_mut::<Vec<MapUnit>>() else {
            return;
        };
        let deploy: Vec<_> = std::mem::take(deployments)
            .into_iter()
            .filter(|map| self.grid.combat_tile(map.tile) && !self.reserved(map.tile, None))
            .collect();
        let count = deploy.len() as i64;
        for (order, map) in deploy.into_iter().enumerate() {
            let index = self.actors.len();
            let mut actor = Actor::from_unit(map.content, map.tile, map.name, &self.buff_seq);
            actor.fields.dir = map.dir;
            actor.field_owner = Some(map.owner);
            actor.token = Some(Token {
                owner: Some(index),
                kind: TokenKind::Map,
                removed: false,
            });
            self.push_actor(actor);
            self.install_actor_hooks(index);
            if self.land(index, &json!({})) && self.deploy(index, false) {
                self.actors[index].aggro = order as i64 - count;
                self.actors[index].opening_rank = Some(order as i64 - count);
            } else {
                self.remove_actor_handlers(index);
            }
        }
    }
}
