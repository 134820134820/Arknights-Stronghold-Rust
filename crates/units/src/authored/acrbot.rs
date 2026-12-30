use super::*;

pub(super) const SKILLS: &[&str] = &["skchr_acrbot_1"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    let bat = bat_mod(
        val("base_attack_time", 0.0),
        unit.stats.bat,
        yes(&d["skillText"], "intervalShorter"),
    );
    bat_layered(&d["skill"], &mut skill.mods, bat);
    attack_bonus(skill, bb);
    push_mod(&mut skill.mods, "hpPct", val("max_hp", 0.0));
    skill.attack_allies_and_ignore_abnormal = true;
    let t1 = &d["namedTalents"][1]["bb"];
    // 酋长之威: attacks hit every blocked enemy at once.
    unit.profile.hit_all_blocked = true;
    let mods: Mods = [
        ("rangeExtend", n(t1, "ability_range_forward_extend", 0.0)),
        ("blockCnt", n(t1, "block_cnt", 0.0)),
    ]
    .into_iter()
    .filter(|(_, value)| *value != 0.0)
    .map(|(key, value)| (key.into(), value))
    .collect();
    if !mods.is_empty() {
        unit.talents.push(Talent::Permanent {
            key: "acrbot:chief".into(),
            mods,
        });
    }
    let scale = n(tb, "damage_scale", 0.0);
    if scale > 0.0 && scale < 1.0 {
        unit.talents.push(Talent::ReduceDamageFromBlocked { scale });
    }
    unit.talents.push(Talent::DeathArts {
        delay: 0.7,
        scale: n(t, "atk_scale", 1.0),
        radius: n(t, "projectile_range", 1.7),
        stun: n(t, "stun", 0.0),
    });
    Ok(())
}
