use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_halo_1", "skchr_halo_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw_skill = &d["skill"];
    let bb = &raw_skill["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    if skill.id == "skchr_halo_1" {
        skill.kind = instant_kind(skill.charges);
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(val("atk_scale", 1.0));
        skill.attack.chain = Some(Chain {
            count: val("chain.max_target", 3.0).max(1.0) as usize,
            falloff: num(&tb["attack@chain.atk_scale"]).map_or(0.15, |scale| 1.0 - scale),
            sluggish: val("sluggish", n(tb, "attack@sluggish", 0.5)),
        });
        skill.max_targets = Some(val("max_target", 2.0) as usize);
    } else {
        attack_bonus(skill, bb);
        skill.range = grid(&raw_skill["rangeGrid"])
            .filter(|grid| !grid.is_empty())
            .or_else(|| skill.trigger_range.clone());
        skill.max_targets = Some(val("attack@max_target", 2.0) as usize);
        // Both beams use the resting chain profile, including the module's falloff.
    }
    // This deployment-relative clock starts over on redeploy.
    let interval = n(t, "interval", 15.0);
    let step = n(t, "attack_speed", 0.0);
    if interval > 0.0 && step > 0.0 {
        unit.talents.push(Talent::TimedAttackSpeed {
            interval,
            first: First::AfterInterval,
            step,
            cap: n(t, "max_stack_cnt", 5.0) as usize,
        });
    }
    Ok(())
}
