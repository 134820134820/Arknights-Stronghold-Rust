use super::*;

pub(super) fn apply(i: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let block = n(&p["block_cnt"]);
    let taunt = n(&p["taunt_level"]);
    let mods: Map<_, _> = [("blockCnt", block), ("taunt", taunt)]
        .into_iter()
        .filter(|(_, value)| *value != 0.0)
        .map(|(key, value)| (key.into(), json!(value)))
        .collect();
    if !mods.is_empty() {
        push(&mut effects.buffs[i], format!("{tag}:snow"), mods);
    }
}
