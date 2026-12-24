use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, StatusEvent};
use simcore_model::math::hypot;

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
    aspd: f64,
    slow: Option<(f64, f64)>,
    distance: Option<(f64, f64, f64)>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    attack_bonus(skill, bb);
    let distance =
        num(&tb["max_dist"]).map(|hi| (n(tb, "damage_scale", 0.), n(tb, "min_dist", 0.), hi));
    let slow = (skill.id == S2).then(|| {
        (
            n(bb, "attack@move_speed", 0.).abs(),
            n(bb, "attack@duration", 0.),
        )
    });
    skill.attack.enabled = slow.is_some();
    unit.kit_config = Some(std::sync::Arc::new(Cuttle {
        aspd: n(t, "attack_speed", 0.),
        slow,
        distance,
    }));
    unit.install_owned_hooks = Some(install_cuttle);
    Ok(())
}

/// Her talent on the squad: being in the squad is enough, whether she stands or not, and two of her add up.
fn quicken(b: &mut Battle, owner: usize, target: usize, aspd: f64) {
    let a = &b.actors()[target];
    if !a.is_operator()
        || a.field_seat() != b.actors()[owner].field_seat()
        || !a.character_id().is_some_and(|id| ABYSSAL.contains(&id))
        || a.buffs().iter().any(|f| f.key == ABYSS && f.source == Some(owner))
    {
        return;
    }
    let mut buff = Buff::new(ABYSS, json!({"aspd": aspd}));
    buff.source = Some(owner);
    buff.persist = true;
    buff.independent_limit = Some(usize::MAX);
    b.actor_mut(target).put(buff);
}

fn install_cuttle(b: &mut Battle, owner: usize) {
    let c = *b.actors()[owner].unit_config::<Cuttle>().unwrap();
    if c.aspd != 0. {
        for target in 0..b.actors().len() {
            quicken(b, owner, target, c.aspd);
        }
        // a piece that joins mid-fight
        b.hooks_mut().install_unit.on_owned(owner, 0, false, |b, target| {
            let owner = b.hook_owner().unwrap();
            let aspd = b.actors()[owner].unit_config::<Cuttle>().unwrap().aspd;
            quicken(b, owner, target, aspd);
        });
    }
    let h = b.hooks_mut();
    if c.distance.is_some_and(|(scale, _, _)| scale > 0.) {
        h.on_damage_hit.on_owned(owner, 0, false, |b, j, d| {
            let i = b.hook_owner().unwrap();
            if d.source != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            let t = &b.actors()[j];
            if !a.alive || a.hidden || !t.is_enemy() || d.kind == DamageType::Element {
                return;
            }
            if let Some((scale, lo, hi)) = a.unit_config::<Cuttle>().and_then(|c| c.distance) {
                let d0 = hypot(t.x - a.x, t.y - a.y);
                d.multiplier *= 1.
                    + scale
                        * if hi > lo {
                            ((d0 - lo) / (hi - lo)).clamp(0., 1.)
                        } else {
                            1.
                        };
            }
        });
    }
    if c.slow.is_some() {
        h.on_before_attack
            .on_owned(owner, 0, false, |b, i, targets, _, _| {
                if b.hook_owner() == Some(i) && b.actors()[i].active {
                    targets.retain(|&j| b.actors()[j].hp_ratio() >= 0.5);
                }
            });
        h.on_attack_hit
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
