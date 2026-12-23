use super::*;

struct Context<'a> {
    player: &'a Value,
    data: &'a Value,
    id: &'a str,
    p: &'a Value,
    elite: &'a [bool],
    definitions: &'a [&'a Value],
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
    definitions: &[&Value],
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    let id = s(&player["bandId"]);
    let command = s(&player["commandEffectId"]);
    let buffs = preset_rows(player, data)?;

    for buff in buffs {
        if map_grant(buff, data).map_err(|error| format!(
            "unsupported preset map effect (bandId={id}, commandEffectId={command}): {error}"
        ))?.is_some() {
            continue;
        }
        let key = s(&buff["bbKey"]);
        let p = &buff["p"];
        let ctx = Context {
            player,
            data,
            id,
            p,
            elite,
            definitions,
        };
        let handler = lookup(key);
        if handler.is_some_and(|(before_map, apply)| before_map && apply(&ctx, effects)) {
            continue;
        }
        if handler.is_some_and(|(before_map, apply)| !before_map && apply(&ctx, effects)) {
            continue;
        }
        if !key.is_empty() && (handler.is_none() || !definitions.iter().all(|unit| unit.is_null()))
        {
            return Err(format!(
                "unsupported battle preset {key} (bandId={id}, commandEffectId={command})"
            ));
        }
    }
    super::marks::install(player, data, effects)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn command_map_grant(key: &str) -> Result<(), String> {
        let row = json!({"key":"auto_chess_change_map","p":{
            "cnt":1,"common_condition":"condition_golden_chess_le",(key):1
        }});
        let data = json!({
            "effects":{"aceffect_band_61":[row]},
            "mapUnits":{"char_605_cmedic":{}},
        });
        install(
            &json!({"bandId":"band_equipment","commandEffectId":"aceffect_band_61"}),
            &data,
            &[],
            &[],
            &mut PlayerEffects::default(),
        )
    }

    #[test]
    fn the_medic_command_works_after_switching_from_equipment() {
        command_map_grant("char_605_cmedic#1").unwrap();
    }

    #[test]
    fn unknown_map_alias_stays_unsupported() {
        for alias in ["", "char_605_cmedic#5", "trap_unknown#1"] {
            let error = command_map_grant(alias).unwrap_err();
            assert!(error.contains("unsupported preset map effect"), "{error}");
            assert!(
                error.contains("band_equipment") && error.contains("aceffect_band_61"),
                "{error}"
            );
        }
    }
}
