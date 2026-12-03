use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_vigna_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    attack_bonus(skill, bb);
    push_mod(
        &mut skill.mods,
        "batPct",
        bat_mod(val("base_attack_time", 0.0), unit.stats.bat, false),
    );
    unit.talents.push(Talent::AttackCritBuff {
        normal: n(t, "prob1", 0.0),
        active: n(t, "prob2", 0.0),
        atk_pct: n(t, "atk", 0.0),
    });
    if !tb["hp_ratio"].is_null() {
        unit.talents.push(Talent::LowHpTargetScale {
            ratio: n(tb, "hp_ratio", 0.0),
            scale: n(tb, "atk_scale", 1.0),
        });
    }
    Ok(())
}
