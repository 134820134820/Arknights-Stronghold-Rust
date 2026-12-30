use super::*;
use simcore_engine::engine::{Battle, Flag, HealFilter, hooks::Hooks};
pub(super) const SKILLS: &[&str] = &["skchr_chnut_1", "skchr_chnut_2"];
#[derive(Debug, Copy, Clone)]
struct Chestnut {
    ground: f64,
    ratio: f64,
    direct: f64,
    repeat: f64,
    second: bool,
}
#[derive(Debug, Default)]
struct Treatment {
    direct: bool,
    previous: Option<usize>,
    /// The skill's last attack went to the patient of the one before.
    again: bool,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let second = s.id == SKILLS[1];
    if second {
        push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.));
        s.range = grid(&raw["rangeGrid"]);
    } else {
        s.kind = instant_kind(s.charges);
    }
    u.kit_config = Some(std::sync::Arc::new(Chestnut {
        ground: n(&d["namedTalents"][0]["bb"], "ep_heal_scale", 1.),
        ratio: n(&d["traitBb"], "ep_heal_ratio", 0.5),
        direct: n(bb, "trait_scale", 1.),
        repeat: n(bb, "attack@heal_continuously_scale", 1.),
        second,
    }));
    Ok(())
}
/// S1's patient: the ally with the most injury in a single element, then the lowest HP ratio. An element in
/// burst recovery counts as uninjured. Allies with full HP and no element injury are skipped,
/// unless everyone is full: then the first of the whole order takes the heal. She may pick herself.
fn patient(b: &Battle, i: usize) -> Option<usize> {
    let mut list: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|&(j, a)| {
            a.alive
                && !a.is_enemy()
                && !a.hidden
                && !a.is_device()
                && (i == j || !a.flag(Flag::Isolated))
                && b.in_current_range(i, j)
        })
        .map(|(j, _)| j)
        .collect();
    let needs = |j: usize| b.needs_ally_heal(i, j) || b.needs_element_heal(i, j);
    if list.iter().any(|&j| needs(j)) {
        list.retain(|&j| needs(j));
    }
    list.into_iter()
        .min_by(|&j, &k| b.heal_order(HealFilter::ElementThenHpRatio, j, k))
}
fn ground_scale(b: &Battle, j: usize, c: Chestnut) -> f64 {
    if b.battlefield().terrain_low(b.actors()[j].tile()) { c.ground } else { 1. }
}
pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Chestnut>().copied() else {
            return;
        };
        if c.second {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Treatment>()
                .previous = None;
        } else {
            // S1 takes its patient at the start of the cast.
            let patient = patient(b, i).into_iter().collect();
            b.set_spell_targets(i, patient);
        }
    });
    h.on_before_attack.on(0, false, |b, i, targets, _, _| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Chestnut>() else {
            return;
        };
        let active = c.second && a.active;
        let Some(&j) = targets.first() else { return };
        if active {
            let m = b.actor_mut(i).content_mut().get_or_default::<Treatment>();
            m.again = m.previous == Some(j);
            m.previous = Some(j);
        }
    });
    h.on_skill_spell.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Chestnut>().copied() else {
            return;
        };
        if c.second {
            return;
        }
        if let Some(j) = b.spell_targets(i).first().copied().filter(|&j| b.actors()[j].alive) {
            let atk = b.actors()[i].attack();
            let ground = ground_scale(b, j, c);
            b.actor_mut(i).content_mut().get_or_default::<Treatment>().direct = true;
            b.heal(i, j, atk, false);
            // Scale the trait's elemental recovery after calculating
            // its base amount from ATK and the recovery ratio.
            b.heal_element(j, atk * c.ratio * c.direct * ground, None);
            b.actor_mut(i).content_mut().get_or_default::<Treatment>().direct = false;
        }
    });
    h.on_heal.modifier(None, 0, |b, i, j, amt, opts| {
        let Some(i) = i else { return };
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Chestnut>().copied() else {
            return;
        };
        let mem = a.content.get::<Treatment>();
        if opts.regen || mem.is_some_and(|m| m.direct) {
            return;
        }
        let skill = b.heal_shot_is_skill() == Some(true);
        let mult = if skill && mem.is_some_and(|m| m.again) { c.repeat } else { 1. };
        *amt *= mult;
        let base = a.attack() * c.ratio;
        let ground = ground_scale(b, j, c);
        let extra = base * ground * mult - base;
        if extra > 0. {
            b.heal_element(j, extra, None);
        }
    });
}
