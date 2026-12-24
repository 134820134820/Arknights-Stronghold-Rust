use super::*;
use simcore_engine::engine::{Attr, Battle};

pub(super) const SKILLS: &[&str] = &["skchr_swllow_1", "skchr_swllow_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    skill.attack.enabled = true;
    if skill.id == "skchr_swllow_2" {
        attack_bonus(skill, bb);
        skill.attack.hits = Some(n(&d["skillText"], "shotCount", 3.0) as usize);
    } else {
        skill.kind = instant_kind(skill.charges);
        skill.attack.attack_scale = Some(val("atk_scale", 1.0));
        skill.attack.hits = Some(n(&d["skillText"], "shotCount", 2.0) as usize);
    }
    let probability = n(t, "prob", 0.0);
    if probability > 0.0 {
        unit.profile.impact_critical = Some((probability, n(t, "atk_scale", 1.0)));
    }
    let aspd = n(t, "attack_speed", 0.0);
    if aspd != 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "swllow:wind".into(),
            mods: vec![("aspd".into(), aspd)],
        });
    }
    let aspd = n(&d["moduleTalents"], "attack_speed", 0.0);
    if aspd > 0.0 {
        unit.kit_config = Some(std::sync::Arc::new(ModuleAspd(aspd)));
        unit.install_owned_hooks = Some(install_module);
    }
    Ok(())
}

#[derive(Debug)]
struct ModuleAspd(f64);

fn install_module(battle: &mut Battle, i: usize) {
    let &ModuleAspd(aspd) = battle.actors()[i].unit_config::<ModuleAspd>().unwrap();
    battle.hold_aura_on(i, Watch::ANYONE, move |battle| {
        let on = battle.actors()[i].is_alive() && battle.range_has(i, true, 1);
        battle.hold_stats(i, "swllow:ground", on.then(|| [(Attr::Aspd, aspd)]));
    });
}
