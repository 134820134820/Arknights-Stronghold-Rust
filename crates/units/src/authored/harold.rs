use super::*;
use simcore_engine::engine::hooks::Hooks;
use std::rc::Rc;
pub(super) const SKILLS: &[&str] = &["skcom_heal_up[3]", "skchr_harold_2"];
#[derive(Debug, Clone, Copy)]
struct Harold {
    cut: f64,
    second: bool,
    ratio: f64,
    extra: f64,
}
#[derive(Debug, Default)]
struct Patients(Vec<usize>);
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let second = s.id == SKILLS[1];
    s.trigger_heal = Some(true);
    if second {
        push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.));
    } else {
        push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
    }
    u.kit_config = Some(Rc::new(Harold {
        cut: n(&d["namedTalents"][0]["bb"], "ep_damage_resistance", 0.).clamp(0., 1.),
        second,
        ratio: n(&d["traitBb"], "ep_heal_ratio", 0.5),
        extra: n(bb, "trait_scale", 1.) - 1.,
    }));
    Ok(())
}
pub(super) fn install(h: &mut Hooks) {
    h.on_element_hit.on(20, false, |b, j, d| {
        let a = &b.actors()[j];
        if a.is_enemy() || a.largest_gauge() <= 500. || d.kind != DamageType::Element {
            return;
        }
        let mut previous = 0.;
        for cut in (0..b.operator_count())
            .filter(|&i| b.actors()[i].is_alive() && b.in_current_range(i, j))
            .filter_map(|i| b.actors()[i].unit_config::<Harold>().map(|c| c.cut))
        {
            if cut > previous {
                d.multiplier *= (1. - cut) / (1. - previous);
                previous = cut;
            }
        }
    });
    h.on_before_attack.on(0, false, |b, i, targets, _, _| {
        let a = &b.actors()[i];
        if !a.active || !a.unit_config::<Harold>().is_some_and(|c| c.second) {
            return;
        }
        let mut list = (0..b.actors().len())
            .filter(|&j| {
                b.in_current_range(i, j) && (b.needs_ally_heal(i, j) || b.needs_element_heal(i, j))
            })
            .collect::<Vec<_>>();
        list.sort_by(|&j, &k| {
            let (a, z) = (&b.actors()[j], &b.actors()[k]);
            z.healable_element_injury()
                .total_cmp(&a.healable_element_injury())
                .then_with(|| a.hp_ratio().total_cmp(&z.hp_ratio()))
                .then_with(|| a.deployment().cmp(&z.deployment()))
        });
        if !list.is_empty() {
            list.truncate(targets.len().max(1));
            *targets = list;
        }
        let half = targets
            .iter()
            .copied()
            .filter(|&j| b.actors()[j].largest_gauge() > 500.)
            .collect();
        b.actor_mut(i).content_mut().insert(Patients(half));
    });
    h.on_attack_heal.on(0, false, |b, i, j, _, _, _| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Harold>() else {
            return;
        };
        if a.active
            && c.second
            && c.extra > 0.
            && a.content
                .get::<Patients>()
                .is_some_and(|p| p.0.contains(&j))
        {
            b.heal_element(j, a.attack() * c.ratio * c.extra, None);
        }
    });
}
