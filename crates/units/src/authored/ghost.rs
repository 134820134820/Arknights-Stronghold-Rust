use super::*;
use simcore_engine::engine::{Battle, hooks::Hooks};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skcom_atk_up[3]", "skchr_ghost_2"];

#[derive(Debug)]
struct Specter {
    stun: Option<f64>,
    undying: bool,
    blocked_scale: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    attack_bonus(skill, bb);
    unit.install_owned_hooks = Some(install_owned);
    unit.kit_config = Some(Rc::new(Specter {
        stun: (skill.id == SKILLS[1]).then(|| n(bb, "stun", 0.)),
        // 肉斩骨断 "技能期间不会因为生命值降到0以下而被撤退" also when it is not the season default
        // (V3_1 defaults to skcom_atk_up[3]; upstream dev af85676c keys the same spec under skills[id]).
        undying: skill.id == SKILLS[1] && d["otherBody"] != true,
        blocked_scale: n(&d["traitBb"], "atk_scale", 1.),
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
    h.on_fatal.on(10, false, |b, i, _, _, prevented| {
        let a = &b.actors()[i];
        if a.active && a.unit_config::<Specter>().is_some_and(|cfg| cfg.undying) {
            *prevented = true;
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

fn install_owned(b: &mut Battle, owner: usize) {
    if b.actors()[owner]
        .unit_config::<Specter>()
        .unwrap()
        .blocked_scale
        == 1.
    {
        return;
    }
    b.hooks_mut()
        .on_damage_hit
        .on_owned(owner, 0, false, |b, target, hit| {
            let i = b.hook_owner().unwrap();
            if hit.source == Some(i)
                && hit.is_attack
                && b.actors()[target].is_enemy()
                && b.actors()[target].blocker.is_some()
            {
                hit.amount *= b.actors()[i]
                    .unit_config::<Specter>()
                    .unwrap()
                    .blocked_scale;
            }
        });
}
