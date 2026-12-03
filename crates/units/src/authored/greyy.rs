use super::*;

pub(super) const SPLASH_RADIUS: f64 = 1.0;

pub(super) const SKILLS: &[&str] = &["skchr_greyy_2", "skcom_magic_rage[2]"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    push_mod(&mut skill.mods, "aspd", val("attack_speed", 0.0));
    let sl = n(t, "sluggish", 0.0);
    if sl > 0.0 {
        if skill.id == "skchr_greyy_2" {
            return Err(format!("unit extended hit {}", unit.id));
        }
        unit.profile.status = Some(status(Status::Sluggish, sl));
    }
    Ok(())
}
