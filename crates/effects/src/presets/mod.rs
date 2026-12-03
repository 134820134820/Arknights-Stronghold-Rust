use super::*;

struct Context<'a> {
    player: &'a Value,
    data: &'a Value,
    command: &'a str,
    id: &'a str,
    p: &'a Value,
    elite: &'a [bool],
    positions: &'a [&'a str],
    definitions: &'a [&'a Value],
    mode: &'a Value,
}

impl Context<'_> {
    fn buff(
        &self,
        effects: &mut PlayerEffects,
        tag: String,
        mods: Map<String, Value>,
        elite_only: bool,
    ) {
        for (i, unit) in self.definitions.iter().enumerate() {
            if !unit.is_null() && (!elite_only || self.elite[i]) {
                push(&mut effects.buffs[i], tag.clone(), mods.clone());
            }
        }
    }
}

type Handler = fn(&Context<'_>, &mut PlayerEffects) -> bool;

include!(concat!(env!("OUT_DIR"), "/presets.rs"));

pub(super) fn install(
    player: &Value,
    data: &Value,
    elite: &[bool],
    positions: &[&str],
    definitions: &[&Value],
    mode: &Value,
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    let id = s(&player["bandId"]);
    let command = s(&player["commandEffectId"]);
    let buffs = if !command.is_empty() {
        &data["effects"][command]
    } else if !id.is_empty() {
        &data["presets"][id]["buffs"]
    } else {
        &Value::Null
    };
    // Map-wide grants follow the preset id even when a command record replaces its buffs.
    if !medic_band(data, id) && list(&data["presets"][id]["buffs"]).iter().any(is_map_grant) {
        return Err(unsupported("preset map effect", id));
    }
    if (!command.is_empty() || !id.is_empty()) && !buffs.is_array() {
        return Err(unsupported(
            "preset record",
            if command.is_empty() { id } else { command },
        ));
    }

    for buff in list(buffs) {
        let key = s(&buff["bbKey"]);
        let p = &buff["p"];
        let ctx = Context {
            player,
            data,
            command,
            id,
            p,
            elite,
            positions,
            definitions,
            mode,
        };
        let handler = lookup(key);
        if handler.is_some_and(|(before_map, apply)| before_map && apply(&ctx, effects)) {
            continue;
        }
        if s(&buff["key"]) == "auto_chess_change_map" {
            if medic_band(data, id) {
                continue;
            }
            if is_map_grant(buff) {
                return Err(unsupported("preset map effect", id));
            }
        }
        if handler.is_some_and(|(before_map, apply)| !before_map && apply(&ctx, effects)) {
            continue;
        }
        if !key.is_empty() && !definitions.iter().all(|unit| unit.is_null()) {
            return Err(unsupported("battle preset", id));
        }
    }
    super::marks::install(player, data, effects)
}
