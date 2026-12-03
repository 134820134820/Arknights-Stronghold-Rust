use super::*;

pub(super) const SKILLS: &[&str] = &["skcom_atk_up[2]", "skchr_skgoat_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    if skill.id == "skchr_skgoat_2" {
        // The selected alternate uses the generic implementation's one start effect.
        skill.attack.enabled = true;
        skill.attack.no_attack = true;
        let duration = val("sluggish", 0.0);
        if duration > 0.0 {
            skill.start.push(SkillStart::StatusInRange(status(
                Status::Sluggish,
                duration,
            )));
        }
    } else {
        attack_bonus(skill, bb);
    }
    let extra = n(t, "sluggish", 0.0);
    if extra > 0.0 {
        unit.profile.status = Some(status(Status::Sluggish, n(tb, "sluggish", 0.8) + extra));
    }
    Ok(())
}
