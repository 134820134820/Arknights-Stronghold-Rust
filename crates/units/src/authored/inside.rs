use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_inside_1", "skchr_inside_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    if n(t, "ally_ammo", 0.0) > 0.0 {
        return Err(format!("unit ally ammo grant {}", unit.id));
    }
    skill.kind = SkillKind::Ammo;
    if skill.id == "skchr_inside_2" {
        skill.ammo = val("attack@trigger_time", 1.0) as usize;
        attack_bonus(skill, bb);
        let bat = bat_mod(
            val("base_attack_time", 0.0),
            unit.stats.bat,
            yes(&d["skillText"], "intervalShorter"),
        );
        push_mod(&mut skill.mods, "batPct", bat);
        push_mod(&mut skill.mods, "taunt", -1.0);
        skill.target_priority = Some(TargetPriority::Ranged);
    } else {
        skill.ammo = val("attack@trigger_time", 4.0).max(1.0) as usize;
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(val("attack@atk_scale", 1.0));
    }
    unit.talents.push(Talent::AmmoAfterDeployment {
        after: n(t, "duration", 0.0),
        ammo: n(t, "self_ammo", 0.0),
    });
    Ok(())
}
