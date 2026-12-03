use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_estell_2", "skcom_atk_up[2]"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0];
    let tb = &d["traitBb"];
    let t = &talent["bb"];
    attack_bonus(skill, bb);
    skill.no_heal = skill.id == "skchr_estell_2";
    unit.talents.push(Talent::HealNearbyDeath {
        ratio: n(t, "hp_ratio", 0.0),
        range: grid(&talent["rangeGrid"]),
    });
    if !tb["damage_resistance"].is_null() {
        unit.talents.push(Talent::ReducePhysicalAboveHp {
            ratio: n(tb, "hp_ratio", 0.0),
            resistance: n(tb, "damage_resistance", 0.0),
        });
    }
    Ok(())
}
