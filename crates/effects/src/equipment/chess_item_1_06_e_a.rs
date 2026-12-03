use super::*;

pub(super) fn apply(i: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let regen = n(&p["value"]);
    if regen > 0. {
        let mods = Map::from_iter([("hpRegen".into(), json!(regen))]);
        push_with_flags(
            &mut effects.buffs[i],
            format!("{tag}:rainbow"),
            mods,
            json!({"noHeal":true}),
        );
    }
}
