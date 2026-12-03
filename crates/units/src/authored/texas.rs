use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_texas_2", "skcom_charge_cost[3]"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw_skill = &d["skill"];
    let bb = &raw_skill["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    skill.kind = SkillKind::Instant;
    skill.start.push(SkillStart::Dp(val("cost", 0.0)));
    if skill.id == "skchr_texas_2" {
        skill.start.push(SkillStart::RangeArts {
            range: grid(&raw_skill["rangeGrid"]).ok_or("unit skill range missing")?,
            scale: val("atk_scale", 0.0),
            hits: 2,
            stun: val("stun", 0.0),
        });
    } else {
        skill.rule = SkillTrigger::SpFull;
    }
    let dp = n(t, "cost", 0.0);
    if dp > 0.0 {
        unit.talents.push(Talent::InitialDp(dp));
    }
    Ok(())
}
