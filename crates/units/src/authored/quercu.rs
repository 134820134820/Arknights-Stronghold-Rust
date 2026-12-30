use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_quercu_1", "skchr_quercu_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    unit.mode_auras = &["talent:protect"];
    // The season's selected skill, trait and potential-adjusted talent
    // blackboards are already resolved in the unit definition.
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    skill.attack.enabled = true;
    skill.attack.damage = Some(DamageType::Heal);
    skill.attack.heal_count = Some(1);
    skill.attack.heal_scale = Some(n(tb, "heal_scale", 0.75));
    skill.attack.projectile = Some(Projectile::None);
    if skill.id == "skchr_quercu_1" {
        skill.kind = SkillKind::Toggle;
        attack_bonus(skill, bb);
    } else {
        skill.kind = SkillKind::Duration;
        push_mod(&mut skill.mods, "aspd", val("attack_speed", 0.0));
        // Give SP after the healing hit, subject to the recipient's SP lock.
        skill.attack.heal_hit_sp = val("sp", 0.0);
    }
    let resistance = n(t, "damage_resistance", 0.0);
    if resistance > 0.0 {
        // The native half-second pulse holds the strongest shared protect for
        // 0.75 s; the eligibility check uses a strict HP-ratio comparison.
        unit.talents.push(Talent::ProtectAura {
            ratio: n(t, "hp_ratio", 0.7),
            resistance,
        });
    }
    Ok(())
}
