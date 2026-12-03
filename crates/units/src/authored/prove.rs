use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_prove_1"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    skill.kind = SkillKind::Passive;
    skill.cost = 0.0;
    let step = val("hp_ratio_drop", 0.0);
    let increase = val("atk_scale_up", 0.0);
    if step > 0.0 && increase > 0.0 {
        unit.talents
            .push(Talent::WoundedTargetScale { step, increase });
    }
    unit.talents.push(Talent::FrontTileCrit {
        base: n(t, "prob", 0.0),
        front: n(t, "prob2", 0.0),
        scale: n(t, "atk_scale", 1.0),
    });
    Ok(())
}
