use super::*;
use serde_json::json;

pub(super) const SKILLS: &[&str] = &["skcom_quickattack[3]", "skchr_leto_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    attack_bonus(skill, bb);
    if skill.id == "skchr_leto_2" {
        skill.max_targets = Some(val("attack@max_target", 1.0).max(1.0) as usize);
        skill.attack.ignore_ranged_scale = true;
    } else {
        push_mod(&mut skill.mods, "aspd", val("attack_speed", 0.0));
    }
    let aspd = n(t, "attack_speed", 0.0);
    if aspd > 0.0 {
        unit.talents.push(Talent::StudentSkillAspdAura { aspd });
    }
    Ok(())
}

// Members of the Ursus Student Self-Governing Group.
pub(crate) fn is_student(id: &str) -> bool {
    matches!(
        id,
        "char_196_sunbr"
            | "char_115_headbr"
            | "char_194_leto"
            | "char_405_absin"
            | "char_195_glassb"
            | "char_197_poca"
            | "char_1051_headb2"
    )
}

// S2 opens the ready skills of the students on the field, in deployment order.
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(aspd) = b.actors()[i].unit_content().and_then(|unit| {
            unit.talents.iter().find_map(|talent| match talent {
                Talent::StudentSkillAspdAura { aspd } => Some(*aspd),
                _ => None,
            })
        }) else {
            return;
        };
        // two 烈夏 speed a student up once
        b.hold_aura_on(i, Watch::ALLIES, move |b| {
            let holder = &b.actors()[i];
            let on = holder.alive
                && !holder.is_hidden()
                && holder.active
                && holder.skill_definition().is_some_and(|s| {
                    matches!(
                        s.kind,
                        SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
                    )
                });
            let all = 0..b.actors().len();
            b.lease_strongest(
                all,
                "leto:rush",
                i,
                aspd,
                |b, j| {
                    let ally = &b.actors()[j];
                    on && ally.is_operator()
                        && ally.alive
                        && !ally.is_hidden()
                        && ally.unit_content().is_some_and(|unit| unit.student)
                },
                |_, _| json!({"aspd": aspd}),
            );
        });
    });

    h.on_skill_open.on(0, false, |b, i, skill| {
        use simcore_engine::engine::Flag;
        if skill.id != "skchr_leto_2" {
            return;
        }
        for j in b.ally_indices().collect::<Vec<_>>() {
            let a = &b.actors()[j];
            if j == i
                || !a.alive
                || a.hidden
                || a.flag(Flag::Stun)
                || a.flag(Flag::Silence)
                || !a.unit_content().is_some_and(|c| c.student)
                || !b.skill_ready(j)
            {
                continue;
            }
            // This skill still needs an enemy in range when 烈夏 opens it.
            if a.unit_content()
                .and_then(|c| c.skill.as_ref())
                .is_some_and(|k| k.id == "skchr_poca_3")
                && !b.range_has(j, false, 1)
            {
                continue;
            }
            b.activate_ready_skill(j, simcore_engine::engine::SkillActivation::StoredCharge);
        }
    });
}
