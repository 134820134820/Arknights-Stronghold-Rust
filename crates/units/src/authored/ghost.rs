use super::*;
use simcore_engine::engine::hooks::Hooks;

pub(super) const SKILLS: &[&str] = &["skcom_atk_up[3]", "skchr_ghost_2"];

#[derive(Debug)]
struct Specter {
    stun: Option<f64>,
    undying: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    attack_bonus(skill, bb);
    unit.kit_config = Some(std::sync::Arc::new(Specter {
        stun: (skill.id == SKILLS[1]).then(|| n(bb, "stun", 0.)),
        // 肉斩骨断: she does not retreat when her HP drops to 0 during the skill.
        undying: skill.id == SKILLS[1] && d["otherBody"] != true,
    }));
    let talent = &d["namedTalents"][0]["bb"];
    let mods: Vec<_> = [
        ("hpPct", n(talent, "max_hp", 0.0)),
        (
            "hpRegenRatio",
            n(talent, "hp_recovery_per_sec_by_max_hp_ratio", 0.0),
        ),
    ]
    .into_iter()
    .filter(|(_, value)| *value != 0.0)
    .map(|(key, value)| (key.into(), value))
    .collect();
    if !mods.is_empty() {
        unit.talents.push(Talent::Permanent {
            key: "talent:ghost".into(),
            mods,
        });
    }
    Ok(())
}

pub(super) fn install(h: &mut Hooks) {
    h.on_fatal.on(fatal_order::UNDEADABLE, false, |b, i, _, _, outcome| {
        let a = &b.actors()[i];
        if a.active && a.unit_config::<Specter>().is_some_and(|cfg| cfg.undying) {
            outcome.hold();
        }
    });
    h.on_skill_end.on(0, false, |b, i, _| {
        let a = &b.actors()[i];
        if a.alive
            && let Some(stun) = a
                .unit_config::<Specter>()
                .and_then(|cfg| cfg.stun)
                .filter(|&stun| stun > 0.)
        {
            b.status(i, i, Status::Stun, stun);
        }
    });
}
