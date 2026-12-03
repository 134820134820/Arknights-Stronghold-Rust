use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_sunbr_1", "skchr_sunbr_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    if skill.id == "skchr_sunbr_2" {
        return Err(format!("unit special skill activation {}", unit.id));
    }
    let raw_skill = &d["skill"];
    let bb = &raw_skill["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    skill.range = grid(&raw_skill["rangeGrid"]);
    skill.attack.enabled = true;
    skill.attack.damage = Some(DamageType::Heal);
    skill.attack.heal_count = Some(1);
    skill.kind = instant_kind(skill.charges);
    skill.trigger_heal = Some(true);
    if skill.range.is_some() {
        skill.rule = SkillTrigger::SkillRange;
        skill.trigger_range = skill.range.clone();
        skill.trigger_allies = true;
    }
    skill.attack.heal_scale = Some(val("heal_scale", 1.0));
    skill.attack.projectile = Some(Projectile::None);
    unit.talents.push(Talent::MainHitCritStun {
        probability: n(t, "prob", 0.0),
        scale: n(t, "atk_scale", 1.0),
        stun: n(t, "stun", 0.0),
    });
    if let Some(ratio) = num(&tb["hp_ratio"]).filter(|_| n(tb, "heal_scale", 1.0) != 1.0) {
        unit.talents.push(Talent::LowHpSkillHeal {
            ratio,
            scale: n(tb, "heal_scale", 1.0),
        });
    }
    Ok(())
}
