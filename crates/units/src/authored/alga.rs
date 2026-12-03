use super::*;
use simcore_engine::engine::{AttackType, Battle, Buff, StatusEvent, hooks::Hooks};
use std::rc::Rc;
pub(super) const SKILLS: &[&str] = &["skchr_alga_1", "skchr_alga_2"];
#[derive(Debug)]
struct Alga {
    grid: Range,
    base: f64,
    elite: f64,
    talent_scale: f64,
    duration: f64,
    taunt: f64,
    s2: bool,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let k = &d["skill"];
    let bb = &k["bb"];
    let t = &d["namedTalents"][0];
    let s2 = s.id == SKILLS[1];
    s.attack.enabled = true;
    if s2 {
        push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
        s.range = grid(&k["rangeGrid"]);
    } else {
        s.kind = instant_kind(s.charges);
        s.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        s.attack.hits = Some(2);
    }
    u.kit_config = Some(Rc::new(Alga {
        grid: grid(&t["rangeGrid"]).unwrap_or_default(),
        base: n(&t["bb"], "alga[atk_up].atk", 0.),
        elite: n(&t["bb"], "alga[check_enemy].atk", 0.),
        talent_scale: n(bb, "talent_scale", 1.),
        duration: n(bb, "attack@debuff_duration", 0.),
        taunt: n(bb, "attack@taunt_level", 0.),
        s2,
    }));
    Ok(())
}
fn elite(b: &Battle, i: usize) -> bool {
    let actor = &b.actors()[i];
    actor.is_alive()
        && (actor.is_boss()
            || actor
                .enemy_definition()
                .is_some_and(|e| matches!(e.rank.as_str(), "BOSS" | "ELITE")))
}
fn aura(b: &mut Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    if !a.is_alive() {
        return true;
    }
    let c = a.unit_config::<Alga>().unwrap();
    let strength = c.base.abs() + c.elite.abs() + 1.;
    let check = c.elite != 0.
        && b.current_range_targets(i, true, false, None, 0)
            .iter()
            .any(|&j| elite(b, j));
    let pct = (c.base + if check { c.elite } else { 0. })
        * if c.s2 && a.active { c.talent_scale } else { 1. };
    let targets = allies_for(b, i)
        .into_iter()
        .filter(|&j| b.actors()[j].is_operator() && b.inside_range(i, j, &c.grid))
        .collect::<Vec<_>>();
    for j in targets {
        let a = &b.actors()[j];
        if a.buffs
            .iter()
            .find(|v| v.key == "alga:aura")
            .is_some_and(|v| {
                v.left > 0.05
                    && v.source != Some(i)
                    && v.source
                        .and_then(|s| b.actors()[s].unit_config::<Alga>())
                        .is_some_and(|p| p.base.abs() + p.elite.abs() + 1. > strength)
            })
        {
            continue;
        }
        let mut v = Buff::new("alga:aura", serde_json::json!({"atkPct":pct}));
        v.source = Some(i);
        v.left = 0.6;
        b.actor_mut(j).put(v);
    }
    true
}
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i]
            .unit_config::<Alga>()
            .is_some_and(|c| !c.grid.is_empty() && (c.base != 0. || c.elite != 0.))
        {
            b.every_owned_effect(i, 0.5, true, move |b| aura(b, i));
        }
    });
    h.on_damage_applied.on(0, false, |b, j, d, _, _| {
        let Some(i) = d.source else { return };
        let Some(c) = b.actors()[i].unit_config::<Alga>() else {
            return;
        };
        if !c.s2
            || !b.actors()[i].active
            || !b.actors()[j].is_alive()
            || !b.actors()[j].is_enemy()
            || d.kind != DamageType::Phys
            || d.attack_type != AttackType::Normal
        {
            return;
        }
        let (dur, taunt) = (c.duration, c.taunt);
        if dur > 0. {
            b.status(i, j, Status::Sluggish, dur);
        }
        if taunt != 0. {
            let mut status =
                StatusEvent::new(Status::Taunt, if dur > 0. { dur } else { f64::INFINITY });
            status.value = Some(taunt);
            b.apply_status(Some(i), j, status);
        }
    });
    h.on_before_attack.on(0, false, |b, i, targets, _, _| {
        if b.actors()[i].unit_config::<Alga>().is_none() {
            return;
        }
        let mut best = None;
        for j in b.attack_range_candidates(i) {
            if elite(b, j)
                && best.is_none_or(|k: usize| {
                    b.actors()[j].attack() > b.actors()[k].attack() + 1e-9
                        || ((b.actors()[j].attack() - b.actors()[k].attack()).abs() <= 1e-9
                            && j < k)
                })
            {
                best = Some(j)
            }
        }
        if let Some(j) = best {
            *targets = vec![j];
        }
    });
}
