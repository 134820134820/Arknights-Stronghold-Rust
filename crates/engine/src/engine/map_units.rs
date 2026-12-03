// Prepared stage units enter after the initial board, with an earlier target priority.
use super::*;

#[derive(Debug)]
struct MapUnit {
    slots: Vec<(Tile, String, bool)>,
    content: Rc<UnitContent>,
    name: Value,
}

#[derive(Debug)]
struct MapDeployment {
    seat: usize,
    elites: Vec<usize>,
    by_count: Vec<usize>,
    units: Vec<MapUnit>,
}

pub(super) fn prepare(
    state: &mut ContentState,
    load_unit: LoadUnit,
    players: &[Value],
    data: crate::spec_check::FieldData,
    effects: &Value,
) -> SimResult<()> {
    let held = list(&data.stage["mapChars"])
        .iter()
        .filter_map(|v| tile(&v["pos"]).ok())
        .collect();
    state.insert(token_content::MapSlots(held));
    let mut deployments = Vec::new();
    for (seat, player) in players.iter().enumerate() {
        if let Some(deployment) = prepare_deployment(seat, player, load_unit, data, effects)? {
            deployments.push(deployment);
        }
    }
    state.insert(deployments);
    Ok(())
}

fn prepare_deployment(
    seat: usize,
    p: &Value,
    load_unit: LoadUnit,
    data: crate::spec_check::FieldData,
    effects: &Value,
) -> SimResult<Option<MapDeployment>> {
    let band = p["bandId"].as_str().unwrap_or("");
    for id in match_bands(p, effects) {
        if list(&effects["presets"][id]["buffs"]).iter().any(|buff| {
            buff["key"] == "auto_chess_change_map"
                && buff["p"].as_object().is_some_and(|p| {
                    p.keys()
                        .any(|alias| alias.starts_with("trap_") && alias.contains('#'))
                })
        }) {
            return Err(format!("unsupported match band device override {id}"));
        }
    }
    let Some(map_band) = match_bands(p, effects).find(|id| medic_band(effects, id)) else {
        return Ok(None);
    };
    if let Some(command) = p["commandEffectId"].as_str().filter(|id| !id.is_empty()) {
        if !list(&effects["effects"][command]).iter().any(is_map_grant) {
            return Ok(None);
        }
    }
    let band = if medic_band(effects, band) {
        band
    } else {
        map_band
    };
    let elites: Vec<usize> = list(&data.roster["unit"]["units"][seat])
        .iter()
        .zip(list(&p["units"]))
        .enumerate()
        .filter(|(_, (row, unit))| {
            unit["kind"] == "chess"
                && (row["definition"]["golden"] == true
                    || row["definition"]["id"]
                        .as_str()
                        .is_some_and(|id| id.ends_with("_b")))
        })
        .map(|(i, _)| i)
        .collect();
    let mut ids_by_count = Vec::new();
    let mut definitions = Vec::new();
    let mut units = Vec::new();
    for n in 0..=elites.len() {
        let variant = list(&effects["presets"][band]["buffs"]).iter().find(|b| {
            if b["key"] != "auto_chess_change_map" {
                return false;
            }
            let params = &b["p"];
            let threshold = num(params, "cnt", 0.);
            match params["common_condition"].as_str() {
                Some("condition_golden_chess_le") => n as f64 <= threshold,
                Some("condition_golden_chess_ge") => n as f64 >= threshold,
                _ => false,
            }
        });
        let Some(params) = variant.and_then(|v| v["p"].as_object()) else {
            return Err("unsupported map character condition".into());
        };
        let mut ids = params
            .iter()
            .filter(|(k, v)| k.contains('#') && v.as_f64().is_some_and(|x| x > 0.))
            .filter_map(|(k, _)| k.split_once('#').map(|(id, _)| id));
        let id = ids.next().ok_or("missing map character variant")?;
        if ids.any(|other| other != id) || !effects["mapUnits"][id].is_object() {
            return Err(format!("unsupported map character variant {id}"));
        }
        let index = if let Some(index) = definitions.iter().position(|old| *old == id) {
            index
        } else {
            let index = units.len();
            units.push(prepare_map_unit(id, load_unit, data.stage, effects)?);
            definitions.push(id);
            index
        };
        ids_by_count.push(index);
    }
    Ok(Some(MapDeployment {
        seat,
        elites,
        by_count: ids_by_count,
        units,
    }))
}

fn prepare_map_unit(
    id: &str,
    load_unit: LoadUnit,
    data: &Value,
    effects: &Value,
) -> SimResult<MapUnit> {
    let raw = &effects["mapUnits"][id];
    let mut content = load_unit(&json!({"definition":raw}), "map")?;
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
    let mut slots = vec![];
    for s in list(&data["mapChars"]) {
        if s["key"] == id {
            slots.push((
                tile(&s["pos"])?,
                s["dir"].as_str().unwrap_or("RIGHT").to_owned(),
                s["alias"].as_str().unwrap_or("").contains("multi_only"),
            ));
        }
    }
    Ok(MapUnit {
        slots,
        content: Rc::new(content),
        name: raw["name"].clone(),
    })
}

impl hooks::Hooks {
    pub fn install_map_unit_deployment(&mut self) {
        self.on_battle_start.on(0, true, Battle::deploy_map_units);
    }
}

impl Battle {
    fn deploy_map_units(&mut self) {
        let Some(deployments) = self.content.get_mut::<Vec<MapDeployment>>() else {
            return;
        };
        let deployments = std::mem::take(deployments);
        let prepared = deployments.len() as i64;
        let shared = self.field.players.len() > 1;
        for (order, config) in deployments.into_iter().enumerate() {
            let player = &self.field.players[config.seat];
            let count = config
                .elites
                .iter()
                .filter(|&&i| self.actors[player.roster_start + i].alive)
                .count();
            let map = &config.units[config.by_count[count]];
            let left = player.map_unit((9, 2), "RIGHT", false).0.1;
            let right = player.map_unit((9, 10), "RIGHT", false).0.1;
            let Some((tile, dir, _)) = map
                .slots
                .iter()
                .filter(|(p, _, multi_only)| {
                    (shared || !multi_only) && self.grid.inside(*p) && !self.reserved(*p, None)
                })
                .min_by_key(|(p, _, multi_only)| {
                    (
                        shared && !(left.min(right)..=left.max(right)).contains(&p.1),
                        *multi_only,
                    )
                })
            else {
                continue;
            };
            let index = self.actors.len();
            let mut actor = Actor::from_unit(
                Rc::clone(&map.content),
                *tile,
                map.name.clone(),
                &self.buff_seq,
            );
            actor.fields.dir.clone_from(dir);
            actor.field_owner = Some(config.seat);
            actor.token = Some(Token {
                owner: index,
                kind: TokenKind::Map,
                removed: false,
            });
            self.push_actor(actor);
            self.install_actor_hooks(index);
            if self.deploy(index, false) {
                self.actors[index].aggro = order as i64 - prepared;
            } else {
                self.remove_actor_handlers(index);
            }
        }
    }
}
