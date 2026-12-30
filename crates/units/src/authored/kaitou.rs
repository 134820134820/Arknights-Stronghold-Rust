use super::*;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, hooks::Hooks};
pub(super) const SKILLS: &[&str] = &["skchr_kaitou_1", "skchr_kaitou_2"];

#[derive(Clone, Copy, Debug)]
struct Kaitou {
    warn: f64,
    burst_scale: f64,
    extra: f64,
    gauge_ratio: f64,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    if s.id == SKILLS[0] {
        push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
    } else {
        push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.));
        let desc = d["skill"]["description"].as_str().unwrap_or("");
        let extra = desc
            .split_once("额外攻击")
            .and_then(|(_, tail)| tail.split_once("个目标"))
            .and_then(|(n, _)| if n == "一" { Some(1) } else { n.parse().ok() })
            .unwrap_or(0usize);
        if extra > 0 {
            s.max_targets = Some(1 + extra);
        }
    }
    u.install_owned_hooks = Some(install_warning);
    u.kit_config = Some(std::sync::Arc::new(Kaitou {
        warn: n(&d["namedTalents"][0]["bb"], "atk", 0.),
        burst_scale: n(&d["traitBb"], "damage_scale", 1.),
        extra: n(bb, "attack@extra_ep_damage_scale", 0.),
        gauge_ratio: n(bb, "attack@ep_damage_ratio", 0.),
    }));
    Ok(())
}
fn warn(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Kaitou>().copied() else {
        return;
    };
    if c.warn <= 0. {
        return;
    }
    let want = a.is_alive()
        && b.current_range_targets(i, true, false, None, 0)
            .into_iter()
            .any(|j| {
                b.actors()[j]
                    .buffs
                    .iter()
                    .any(|v| v.key == "apoptosisBurst")
            });
    let has = a.buffs.iter().any(|v| v.key == "kaitou:warn");
    if want && !has {
        b.actor_mut(i).put(Buff::new(
            "kaitou:warn",
            serde_json::json!({"atkPct":c.warn}),
        ));
    } else if !want && has {
        b.actor_mut(i).remove("kaitou:warn");
    }
}
fn install_warning(b: &mut Battle, unit: usize) {
    let h = b.hooks_mut();
    // Registered so that it runs before terrain stealth is refreshed.
    h.on_tick
        .watch(unit, Watch::ANYONE, |b, _| warn(b, b.hook_owner().unwrap()));
    h.on_battle_start.on_owned(unit, 0, false, |b| warn(b, b.hook_owner().unwrap()));
    h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            warn(b, i);
        }
    });
}

pub(super) fn install(h: &mut Hooks) {
    h.on_damage_hit.from_kit::<Kaitou>(0, false, |b, j, d| {
        let Some(i) = d.source else { return };
        let Some(c) = b.actors()[i].unit_config::<Kaitou>().copied() else {
            return;
        };
        let t = &b.actors()[j];
        // The module increases damage against a target recovering from an
        // elemental burst. The skill's own elemental damage also qualifies.
        if t.is_enemy() && c.burst_scale > 1. && t.flag(Flag::BurstLock) && d.kind != DamageType::Element {
            d.multiplier *= c.burst_scale;
        }
        if !t.is_enemy() || !d.is_attack() || !matches!(d.kind, DamageType::Phys | DamageType::Arts) {
            return;
        }
        if b.actors()[i].active
            && c.extra > 0.
            && t.hp() > 0.
            && t.buffs.iter().any(|v| v.key == "apoptosisBurst")
        {
            let mut hit = DamageEvent::classified(
                Some(i),
                DamageType::Elemental,
                b.actors()[i].attack() * c.extra,
                DamagePath::NotApplicable,
                AttackType::Normal,
            );
            hit.element = Some("apoptosis");
            hit.is_skill = true;
            hit.tags = vec!["skill", "kaitou:burst"];
            b.deal_damage(j, hit);
        }
    });
    h.on_damage_taken.from_kit::<Kaitou>(0, false, |b, j, d, n| {
        let Some(i) = d.source else { return };
        let Some(c) = b.actors()[i].unit_config::<Kaitou>() else {
            return;
        };
        if b.actors()[i].active
            && d.is_attack()
            && matches!(d.kind, DamageType::Phys | DamageType::Arts)
            && c.gauge_ratio > 0.
            && n > 0.
            && b.actors()[j].hp() > 0.
        {
            let mut hit = DamageEvent::classified(
                Some(i), DamageType::Element, n * c.gauge_ratio,
                DamagePath::NotApplicable,
                AttackType::None,
            );
            hit.element = Some("apoptosis");
            hit.is_skill = true;
            hit.tags = vec!["skill", "kaitou:apop"];
            b.deal_damage(j, hit);
        }
    });
}
