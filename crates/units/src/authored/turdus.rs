use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_turdus_1", "skchr_turdus_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    let extra = if skill.id == SKILLS[0] {
        skill.kind = SkillKind::Duration;
        push_mod(&mut skill.mods, "aspd", val("attack_speed", 0.));
        val("attack@chain.extra_value", 0.).max(0.) as usize
    } else {
        skill.kind = SkillKind::Instant;
        // S2: the HP is paid when the cast starts. The chain heal comes with the spell, 0.6 s in, on targets chosen
        // just before it.
        skill.start.push(SkillStart::LoseHp(val("turdus_s2[self_damage].hp_ratio", 0.)));
        skill.spell.push(SkillStart::ChainRecovery {
            duration: val("bonus_duration", 0.),
            heal: val("turdus_s2[continues_heal].heal_scale", 0.),
        });
        0
    };
    skill.attack.heal_chain_extra_hops = Some(extra);
    skill.attack.heal_chain_skip_self_falloff = true;
    let chain = unit
        .profile
        .heal_chain
        .as_mut()
        .ok_or("Turdus heal chain missing")?;
    chain.2 = n(t, "attack@chain.atk_scale_2", n(t, "chain.atk_scale_2", 1.));
    Ok(())
}
