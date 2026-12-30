use super::*;
use simcore_engine::engine::{AttackType, DamageEvent, hooks::Hooks};

#[derive(Debug)]
struct ArtsRider(f64);

pub(super) const SKILLS: &[&str] = &["skchr_whitew_1", "skchr_whitew_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    attack_bonus(skill, bb);
    if skill.id == "skchr_whitew_2" {
        skill.max_targets = Some(2);
        skill.attack.enabled = true;
        skill.attack.damage = Some(DamageType::Arts);
        skill.attack.ignore_ranged_scale = true;
        skill.attack.ranged_scale_at_launch = true;
    } else {
        skill.kind = SkillKind::Toggle;
        push_mod(&mut skill.mods, "dodgePhys", val("prob", 0.0));
    }
    let duration = n(t, "duration", 0.0);
    if duration > 0.0 {
        unit.profile.status = Some(status(Status::Silence, duration));
    }
    let module_scale = n(tb, "atk_scale_m", 0.);
    if module_scale > 0. {
        unit.kit_config = Some(std::sync::Arc::new(ArtsRider(module_scale)));
    }
    Ok(())
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_damage_calculate.from_kit::<ArtsRider>(0, false, |b, target, d| {
        if d.tags.contains(&"lord:rider") {
            return;
        }
        let Some(source) = d.source else {
            return;
        };
        let a = &b.actors()[source];
        let Some(&ArtsRider(scale)) = a.unit_config::<ArtsRider>() else {
            return;
        };
        let t = &b.actors()[target];
        if t.is_enemy() && t.alive && t.hp() > 0. {
            let mut child = DamageEvent::from_value(
                source, DamageType::Arts, a.s.atk * scale,
                DamagePath::NotApplicable,
                AttackType::Addition,
            );
            child.tags = vec!["module", "addition", "lord:rider"];
            b.deal_damage(target, child);
        }
    });
}
