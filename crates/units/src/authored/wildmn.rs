use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_wildmn_1", "skchr_wildmn_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw_skill = &d["skill"];
    let bb = &raw_skill["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    if skill.id == "skchr_wildmn_2" {
        attack_bonus(skill, bb);
        skill.range = grid(&raw_skill["rangeGrid"]);
        skill.attack.enabled = true;
        skill.attack.push = Some(val("attack@force", 1.0));
    } else {
        skill.timed_at_deployment(n(raw_skill, "duration", 0.0));
        push_mod(&mut skill.mods, "aspd", val("attack_speed", 0.0));
    }
    unit.talents.push(Talent::DeployCostDiscount {
        cut: n(t, "value", -1.0).abs(),
        cap: n(t, "max_stack_cnt", 1.0),
        every: n(t, "flag", 0.0) == 1.0,
    });
    Ok(())
}
