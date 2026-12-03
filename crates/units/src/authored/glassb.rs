use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_glassb_1", "skchr_glassb_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw_skill = &d["skill"];
    let bb = &raw_skill["bb"];
    let talent = &d["namedTalents"][0];
    let t = &talent["bb"];
    let val = |key, default| n(bb, key, default);
    if skill.id == "skchr_glassb_2" {
        attack_bonus(skill, bb);
        skill.range = grid(&raw_skill["rangeGrid"]).or_else(|| skill.trigger_range.clone());
        skill.max_targets = Some(val("attack@max_target", 1.0).max(1.0) as usize);
    } else {
        let bat = bat_mod(
            val("base_attack_time", 0.0),
            unit.stats.bat,
            yes(&d["skillText"], "intervalShorter"),
        );
        bat_layered(&d["skill"], &mut skill.mods, bat);
    }
    let mods: Mods = [
        ("defPct", n(t, "def", 0.0)),
        ("aspd", n(t, "attack_speed", 0.0)),
    ]
    .into_iter()
    .filter(|(_, value)| *value != 0.0)
    .map(|(key, value)| (key.into(), value))
    .collect();
    if !mods.is_empty() {
        unit.talents.push(Talent::Permanent {
            key: "glassb:talent".into(),
            mods,
        });
    }
    Ok(())
}
