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
    for buff in preset_rows(player, data)? {
        map_grant(buff, data).map_err(|error| {
            format!(
                "unsupported preset map effect (bandId={}, commandEffectId={}): {error}",
                s(&player["bandId"]),
                s(&player["commandEffectId"])
            )
        })?;
    }
    grant(player, data, elite, definitions, effects)?;
    super::marks::install(player, data, effects)
}

/// A landing character takes the strategy's effects on characters. The seat's own rules (redeploy stacks, revives,
/// layers on a fall) are already running and cover it.
pub(super) fn land(
    battle: &mut Battle,
    unit: usize,
    player: &Value,
    data: &Value,
    character: &Character,
) -> Result<(), String> {
    let mut arrival = PlayerEffects {
        buffs: vec![Vec::new()],
        ..PlayerEffects::default()
    };
    grant(
        player,
        data,
        &[character.elite],
        &[&character.definition],
        &mut arrival,
    )?;
    let (live, local) = battle.owner_effects_mut(unit).expect("a landing character has a seat");
    if arrival.hit_modifiers(0).weak_enemy_hit {
        live.hit_modifiers_mut(local).weak_enemy_hit = true;
    }
    put_all(battle, unit, arrival.buffs.remove(0));
    if character.elite {
        elite_dependency::land(battle, unit);
    }
    Ok(())
}

/// The strategy's battle effects on a roster of characters.
fn grant(
    player: &Value,
    data: &Value,
    elite: &[bool],
    definitions: &[&Value],
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    let id = s(&player["bandId"]);
    let command = s(&player["commandEffectId"]);
    for buff in preset_rows(player, data)? {
        if is_map_grant(buff) {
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
    Ok(())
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
