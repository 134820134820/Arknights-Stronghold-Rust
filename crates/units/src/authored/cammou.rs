use super::*;

pub(super) const SKILLS: &[&str] = &["skcom_atk_up[2]", "skchr_cammou_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw_skill = &d["skill"];
    let bb = &raw_skill["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    attack_bonus(skill, bb);
    let aspd = n(t, "attack_speed", 0.0);
    if aspd != 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "cammou:sync".into(),
            mods: vec![("aspd".into(), aspd)],
        });
    }
    if skill.id == "skchr_cammou_2" {
        skill.range = grid(&raw_skill["rangeGrid"]).or_else(|| skill.trigger_range.clone());
        unit.install_owned_hooks = Some(install_owned);
        skill.release_funnel = Some(ReleasedFunnel {
            probability: val("attack@prob", 0.0),
            stun: val("attack@stun", 0.0),
        });
    }
    Ok(())
}

fn install_owned(battle: &mut Battle, owner: usize) {
    battle
        .hooks_mut()
        .on_damage_hit
        .on_owned(owner, 0, false, |b, target, hit| {
            let source = b.hook_owner().unwrap();
            if hit.source != Some(source)
                || !hit.is_attack
                || hit
                    .tags
                    .iter()
                    .any(|tag| matches!(*tag, "drone" | "addition" | "funnel" | "cammou:drone"))
            {
                return;
            }
            let actor = &b.actors()[source];
            let Some(release) = actor
                .skill_definition()
                .and_then(|skill| skill.release_funnel.as_ref())
            else {
                return;
            };
            let (probability, stun) = (release.probability, release.stun);
            if actor.active && stun > 0. && b.actors()[target].alive && b.rng_draw() < probability {
                b.status(source, target, Status::Stun, stun);
            }
        });
}
