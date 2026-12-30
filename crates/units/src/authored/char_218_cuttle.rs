use super::*;
use simcore_engine::engine::{Battle, StatusEvent};

const S2: &str = "skchr_cuttle_2";
const ABYSS: &str = "cuttle:abyss";
const ABYSSAL: &[&str] = &[
    "char_143_ghost",
    "char_263_skadi",
    "char_474_glady",
    "char_4145_ulpia",
    "char_1023_ghost2",
    "char_218_cuttle",
];
pub(super) const SKILLS: &[&str] = &["skcom_atk_up[3]", S2];

#[derive(Debug, Clone, Copy)]
struct Cuttle {
    slow: Option<(f64, f64)>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    attack_bonus(skill, bb);
    let slow = (skill.id == S2).then(|| {
        (
            n(bb, "attack@move_speed", 0.).abs(),
            n(bb, "attack@duration", 0.),
        )
    });
    skill.attack.enabled = slow.is_some();
    let aspd = n(t, "attack_speed", 0.);
    if aspd != 0. {
        unit.talents.push(Talent::RosterPermanent {
            key: ABYSS.into(),
            mods: vec![("aspd".into(), aspd)],
            covers: |id, _, _| ABYSSAL.contains(&id),
            sourced: true,
            at_least: 0,
            adds: true,
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Cuttle { slow }));
    unit.install_owned_hooks = Some(install_cuttle);
    Ok(())
}

fn install_cuttle(b: &mut Battle, owner: usize) {
    let c = *b.actors()[owner].unit_config::<Cuttle>().unwrap();
    let h = b.hooks_mut();
    if c.slow.is_some() {
        h.on_select_attack_targets
            .on_owned(owner, 0, false, |b, i, targets| {
                if b.hook_owner() == Some(i) && b.actors()[i].active {
                    let (priority, limit) = super::strike_targeting(b, i);
                    *targets = b.attack_candidates(i, priority).into_iter()
                        .filter(|&j| b.actors()[j].hp_ratio() >= 0.5)
                        .take(limit.max(1))
                        .collect();
                }
            });
        h.on_attack_buffs
            .on_owned(owner, 0, false, |b, i, j, impact| {
                if b.hook_owner() != Some(i) || !impact.is_skill() || !b.actors()[j].alive {
                    return;
                }
                if let Some((value, duration)) =
                    b.actors()[i].unit_config::<Cuttle>().and_then(|c| c.slow)
                {
                    if value > 0. && duration > 0. {
                        // S2's cut
                        let status = StatusEvent::scaler(Status::Slow, "cuttle:slow", duration, value);
                        b.apply_status(Some(i), j, status);
                    }
                }
            });
    }
}
