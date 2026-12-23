use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_yak_1", "skchr_yak_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    // The selected skill, talent and module-adjusted stats are already
    // resolved from chess.json by the season pack. Both skills retain TAKE_DAMAGE.
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    skill.kind = SkillKind::Duration;
    push_mod(&mut skill.mods, "hpPct", val("max_hp", 0.0));
    if skill.id == "skchr_yak_2" {
        push_mod(&mut skill.mods, "defPct", val("def", 0.0));
        // With layer data, add the skill's resistance bonus to other
        // percentage bonuses. Without it, apply a final multiplier.
        let res = val("magic_resistance", 0.0);
        match crate::layers::layer_mod(&d["skill"], "magic_resistance", Some(res)) {
            Some((key, value)) => crate::layers::merge_mod(&mut skill.mods, key, value),
            None => push_mod(&mut skill.mods, "resMul", 1.0 + res),
        }
    } else {
        push_mod(&mut skill.mods, "hpRegen", val("hp_recovery_per_sec", 0.0));
    }
    let resistance = n(t, "magic_resistance", 0.0);
    if resistance != 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "talent:yak".into(),
            mods: vec![("resFlat".into(), resistance)],
        });
    }
    Ok(())
}
