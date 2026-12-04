// Operator skill and module implementation for char_4078_bdhkgt.
use super::*;
use serde_json::json;
use simcore_engine::engine::Buff;
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_bdhkgt_1"];
const TALENT: &str = "bdhkgt:firstDeploy";

#[derive(Clone, Copy, Debug)]
struct FirstDeployment {
    atk: f64,
    cost: f64,
}

#[derive(Debug)]
struct PendingCost(Option<f64>);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    attack_bonus(skill, bb);
    push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
    // projectile_chr_bdhkgt and its S1 variant share the speed and circle radius.
    unit.profile.projectile = Projectile::Chakram;
    unit.profile.splash_radius = 1.;
    let penetration = n(&d["traitBb"], "def_penetrate_fixed", 0.);
    if penetration > 0. {
        unit.talents.push(Talent::Permanent {
            key: "bdhkgt:pierce".into(),
            mods: vec![("defIgnoreFlat".into(), penetration)],
        });
    }
    let bb = &d["namedTalents"][0]["bb"];
    unit.kit_config = Some(Rc::new(FirstDeployment {
        atk: n(bb, "atk", 0.),
        cost: n(bb, "runtime_cost", 0.),
    }));
    unit.install_owned_hooks = Some(install);
    Ok(())
}

fn install(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<FirstDeployment>().unwrap();
    let base_cost = b.actors()[i].base_deployment_cost();
    let actor = b.actor_mut(i);
    actor.set_base_deployment_cost(base_cost + c.cost);
    let discount = base_cost - actor.base_deployment_cost();
    actor.content_mut().insert(PendingCost(Some(discount)));
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let actor = b.actor_mut(i);
        if let Some(discount) = actor
            .content_mut()
            .get_mut::<PendingCost>()
            .and_then(|cost| cost.0.take())
        {
            let c = *actor.unit_config::<FirstDeployment>().unwrap();
            actor.set_base_deployment_cost(actor.base_deployment_cost() + discount);
            actor.put(Buff::new(TALENT, json!({"atkPct": c.atk})));
        } else {
            actor.remove(TALENT);
        }
    });
}
