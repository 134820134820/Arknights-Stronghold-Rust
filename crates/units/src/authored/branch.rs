use super::*;
use simcore_engine::engine::{Battle, Flag, HealOptions, StatusEvent};
use std::rc::Rc;
#[derive(Debug)]
struct Quake(Vec<[i32; 2]>, f64);
#[derive(Debug)]
struct Branch {
    quake: Option<Quake>,
    resistance: f64,
    heal_ratio: f64,
    blocked_scale: Option<f64>,
}
#[derive(Default, Debug)]
struct Pending(bool);

pub(super) const SKILLS: &[&str] = &["skchr_branch_1", "skchr_branch_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw_skill = &d["skill"];
    let bb = &raw_skill["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    push_mod(&mut skill.mods, "defPct", val("def", 0.0));
    let mut config = Branch {
        quake: None,
        resistance: 0.,
        heal_ratio: n(t, "hp_ratio", 0.),
        blocked_scale: num(&tb["damage_scale"]),
    };
    if skill.id == SKILLS[1] {
        skill.mods.insert(0, ("atkPct".into(), val("atk", 0.0)));
        skill.attack.enabled = true;
        skill.attack.hit_all_blocked = Some(true);
        let duration = val("not_combat", 0.0);
        if duration > 0.0 {
            config.quake = Some(Quake(
                grid(&raw_skill["rangeGrid"]).ok_or("unit skill range missing")?,
                duration,
            ));
        }
    } else {
        config.resistance = (-val("one_minus_status_resistance", 0.)).clamp(0., 0.95);
    }
    unit.install_owned_hooks = Some(install_branch);
    unit.kit_config = Some(Rc::new(config));
    Ok(())
}

fn quake(b: &mut Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    if !a.active || !a.content.get::<Pending>().is_some_and(|p| p.0) {
        return false;
    }
    let Some(Quake(grid, seconds)) = a.unit_config::<Branch>().and_then(|c| c.quake.as_ref())
    else {
        return false;
    };
    let (targets, duration) = (b.grid_targets(i, grid, true), *seconds);
    b.actor_mut(i).content_mut().get_or_default::<Pending>().0 = false;
    for j in targets {
        b.status(i, j, Status::Tremble, duration);
    }
    true
}
pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, k| {
        if k.id == SKILLS[1] {
            b.actor_mut(i).content_mut().get_or_default::<Pending>().0 = true;
        } else if let Some(c) = b.actors()[i].unit_config::<Branch>()
            && c.resistance > 0.
        {
            let mut event = StatusEvent::new(Status::Resist, b.actors()[i].time_left);
            event.value = Some(c.resistance);
            b.apply_status(Some(i), i, event);
        }
    });
    h.on_skill_tick.on_kit::<Branch>(|b, i, k| {
        let a = &b.actors()[i];
        if k.id == SKILLS[1]
            && a.attack_cooldown() <= 0.
            && a.alive
            && !a.hidden
            && !a.flag(Flag::Stun)
            && !a.flag(Flag::Disarm)
            && quake(b, i)
        {
            b.actor_mut(i).start_attack_interval();
        }
    });
}

fn install_branch(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Branch>().unwrap();
    let (quake_enabled, heal, blocked) = (
        c.quake.is_some(),
        c.heal_ratio > 0.,
        c.blocked_scale.is_some(),
    );
    let h = b.hooks_mut();
    if quake_enabled {
        h.on_before_attack_launch
            .on_owned(i, 0, false, |b, i, targets, _| {
                if b.hook_owner() == Some(i) && quake(b, i) {
                    targets.clear();
                    b.actor_mut(i).start_attack_interval();
                }
            });
    }
    if heal {
        h.on_skill_end.on_owned(i, 0, false, |b, i, emits| {
            if emits && b.hook_owner() == Some(i) && b.actors()[i].alive {
                let a = &b.actors()[i];
                let amount = a.max_hp() * a.unit_config::<Branch>().unwrap().heal_ratio;
                // This talent restores HP even when ordinary healing is blocked.
                let options = HealOptions {
                    ignore_heal_free: true,
                    ..HealOptions::SELF
                };
                b.heal_with_options(i, i, amount, options);
            }
        });
    }
    if blocked {
        h.on_damage_hit.on_owned(i, 0, false, |b, i, hit| {
            if b.hook_owner() == Some(i)
                && hit.source.is_some_and(|j| b.actors()[j].blocker == Some(i))
            {
                hit.multiplier *= b.actors()[i]
                    .unit_config::<Branch>()
                    .unwrap()
                    .blocked_scale
                    .unwrap();
            }
        });
    }
}
