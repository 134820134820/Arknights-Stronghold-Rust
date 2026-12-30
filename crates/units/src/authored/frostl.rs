use super::*;
use simcore_engine::engine::{AttackType, DamageEvent, StatusEvent};

pub(super) const SKILLS: &[&str] = &["skchr_frostl_1", "skchr_frostl_2"];

#[derive(Debug)]
struct Frostleaf {
    slow: f64,
    duration: f64,
    bind_chance: Option<f64>,
    module_arts: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0];
    if let Some(range) = grid(&talent["rangeGrid"]).filter(|g| !g.is_empty()) {
        unit.range = range;
    }
    let bat = bat_mod(
        n(&talent["bb"], "base_attack_time", 0.0),
        unit.stats.bat,
        false,
    );
    if bat != 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "frostl:bat".into(),
            mods: vec![("batPct".into(), bat)],
        });
    }
    skill.attack.enabled = true;
    let (duration, bind_chance) = if skill.id == SKILLS[0] {
        skill.kind = instant_kind(skill.charges);
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.0));
        skill.attack.ignore_ranged_scale = true;
        skill.attack.ranged_scale_at_launch = true;
        (n(bb, "duration", 0.0), None)
    } else {
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.0));
        (n(bb, "debuff", 0.0), Some(n(bb, "prob", 0.0)))
    };
    unit.kit_config = Some(std::sync::Arc::new(Frostleaf {
        slow: n(bb, "move_speed", 0.0).abs(),
        duration,
        bind_chance,
        module_arts: n(&d["traitBb"], "atk_scale_m", 0.0),
    }));
    Ok(())
}

pub(super) fn install(h: &mut Hooks) {
    h.on_damage_hit.from_kit::<Frostleaf>(0, false, |b, target, hit| {
        let Some(i) = hit.source else {
            return;
        };
        let a = &b.actors()[i];
        let Some(cfg) = a.unit_config::<Frostleaf>() else {
            return;
        };
        if cfg.module_arts > 0.0
            && a.alive
            && hit.is_attack()
            && !hit.off_target
            && !hit.tags.contains(&"chain")
        {
            // The module deals additional Arts damage.
            let mut extra = DamageEvent::classified(
                Some(i), DamageType::Arts, a.s.atk * cfg.module_arts,
                DamagePath::NotApplicable,
                AttackType::Addition,
            );
            extra.tags.extend(["frostl:module", "addition"]);
            b.deal_damage(target, extra);
        }
    });
    h.on_attack_buffs.on(0, false, |b, i, target, impact| {
        let Some(cfg) = b.actors()[i].unit_config::<Frostleaf>() else {
            return;
        };
        if !impact.is_skill() || !b.actors()[target].alive || cfg.duration <= 0.0 {
            return;
        }
        let (value, duration, chance) = (cfg.slow, cfg.duration, cfg.bind_chance);
        if value > 0.0 {
            // S1 and S2's slow
            let group = if chance.is_some() { "frostl:slow2" } else { "frostl:slow" };
            let slow = StatusEvent::scaler(Status::Slow, group, duration, value);
            b.apply_status(Some(i), target, slow);
        }
        if chance.is_some_and(|p| b.rng_draw() < p) {
            b.status(i, target, Status::Bind, duration);
        }
    });
}
