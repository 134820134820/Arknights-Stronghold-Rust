use super::*;
use simcore_engine::engine::{Battle, Flag, hooks::Hooks};
use std::rc::Rc;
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
    u.kit_config = Some(Rc::new(Chestnut {
        ground: n(&d["namedTalents"][0]["bb"], "ep_heal_scale", 1.),
        ratio: n(&d["traitBb"], "ep_heal_ratio", 0.5),
        direct: n(bb, "trait_scale", 1.),
        repeat: n(bb, "attack@heal_continuously_scale", 1.),
        second,
    }));
    Ok(())
}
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
    if list.iter().any(|&j| j != i) {
        list.retain(|&j| j != i);
    }
    list.into_iter().min_by(|&j, &k| {
        let (a, z) = (&b.actors()[j], &b.actors()[k]);
        z.element_total()
            .total_cmp(&a.element_total())
            .then_with(|| a.hp_ratio().total_cmp(&z.hp_ratio()))
    })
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
        } else if let Some(j) = patient(b, i) {
            let atk = b.actors()[i].attack();
            let ground = if b.actors()[j].is_flying() {
                1.
            } else {
                c.ground
            };
            b.actor_mut(i).content_mut().get_or_default::<Treatment>().direct = true;
            b.heal(i, j, atk, false);
            b.heal_element(j, atk * c.ratio * c.direct * ground, None);
            b.actor_mut(i).content_mut().get_or_default::<Treatment>().direct = false;
        }
    });
    h.on_heal.on(0, false, |b, i, j, amt, opts| {
        let Some(i) = i else { return };
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Chestnut>().copied() else {
            return;
        };
        let mem = a.content.get::<Treatment>();
        if opts.regen || mem.is_some_and(|m| m.direct) {
            return;
        }
        let active = c.second && a.active;
        let mult = if active && mem.and_then(|m| m.previous) == Some(j) {
            c.repeat
        } else {
            1.
        };
        *amt *= mult;
        let base = a.attack() * c.ratio;
        let ground = if b.actors()[j].is_flying() {
            1.
        } else {
            c.ground
        };
        let extra = base * ground * mult - base;
        if extra > 0. {
            b.heal_element(j, extra, None);
        }
        if active {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Treatment>()
                .previous = Some(j);
        }
    });
}
