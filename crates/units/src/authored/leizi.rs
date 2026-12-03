use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_leizi_2", "skcom_atk_up[3]"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    attack_bonus(skill, bb);
    skill.attack.enabled = skill.id == "skchr_leizi_2";
    if n(tb, "sp", 0.0) > 0.0 {
        return Err(format!("unit chain SP grant {}", unit.id));
    }
    let scale = n(t, "atk_scale", 1.0);
    if scale != 1.0 {
        unit.talents
            .push(Talent::BlockedTargetScale { unblocked: scale });
    }
    Ok(())
}
