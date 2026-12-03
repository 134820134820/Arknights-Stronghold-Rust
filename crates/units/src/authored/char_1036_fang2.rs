// server/sim/content/kits/ops/ver-fang2.js.
use super::*;
use simcore_engine::engine::{Battle, DeathReason};
use std::rc::Rc;

const S1: &str = "skchr_fang2_1";
pub(super) const SKILLS: &[&str] = &[S1, "skchr_fang2_2"];

#[derive(Debug)]
struct Fang {
    skill_kill_dp: f64,
    refund: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let mut kill_dp = 0.;
    if skill.id == S1 {
        skill.kind = instant_kind(skill.charges);
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        skill.attack.hits = Some(2);
        kill_dp = n(bb, "cost", 0.);
    } else {
        skill.activate_on_deploy = true;
        skill.attack.hit_all_blocked = Some(true);
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
        push_mod(&mut skill.mods, "blockCnt", n(bb, "block_cnt", 0.));
    }
    let module_ratio = n(&d["moduleTalents"], "withdraw_cost_recover_ratio", 0.);
    let refund = if module_ratio > 0. {
        module_ratio
    } else {
        f64::from(string(d, "trait", "").contains("撤退时返还"))
    };
    unit.install_owned_hooks = Some(install_fang);
    unit.kit_config = Some(Rc::new(Fang {
        skill_kill_dp: kill_dp,
        refund,
    }));
    Ok(())
}

fn install_fang(b: &mut Battle, owner: usize) {
    let cfg = b.actors()[owner].unit_config::<Fang>().unwrap();
    let (kill_dp, refund) = (cfg.skill_kill_dp, cfg.refund);
    let hooks = b.hooks_mut();
    if kill_dp > 0. {
        hooks
            .on_kill_victim
            .on_owned(owner, 0, false, |b, killer, _| {
                let Some(unit) = killer.filter(|&unit| b.hook_owner() == Some(unit)) else {
                    return;
                };
                let actor = &b.actors()[unit];
                if let Some(cfg) = actor.unit_config::<Fang>().filter(|_| actor.active) {
                    b.add_dp(unit, cfg.skill_kill_dp);
                }
            });
    }
    if refund > 0. {
        hooks
            .on_death_context
            .on_owned(owner, 0, false, |b, unit, reason, _, _| {
                if b.hook_owner() == Some(unit) && reason == DeathReason::Retreat {
                    let actor = &b.actors()[unit];
                    if let Some(cfg) = actor.unit_config::<Fang>() {
                        b.add_dp(unit, actor.base_deployment_cost() * cfg.refund);
                    }
                }
            });
    }
}
