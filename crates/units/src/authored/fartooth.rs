use super::*;
use simcore_engine::engine::{Battle, Buff, stage::COLS};
use simcore_engine::engine::{SpGainOptions, SpSource};
use simcore_model::math::hypot;
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skcom_quickattack[3]", "skchr_fartth_3", "skchr_fartth_2"];

#[derive(Debug)]
struct Focus {
    second: bool,
    own_range: Range,
    atk: f64,
    delay: f64,
    far: f64,
    sp: f64,
    scale: f64,
    min: f64,
    max: f64,
}

#[derive(Debug)]
struct Hurt(f64);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"];
    let tb = &d["traitBb"];
    let bb = &d["skill"]["bb"];
    let third = k.id == SKILLS[1];
    let second = k.id == SKILLS[2];
    // S3 has a line range across the whole field, even when a skill change selects it.
    if !second {
        attack_bonus(k, bb);
    }
    push_mod(&mut k.mods, "taunt", n(&t[1]["bb"], "taunt_level", -1.));
    if third {
        k.range = Some((0..COLS).map(|c| [0, c]).collect());
    } else {
        push_mod(&mut k.mods, "aspd", n(bb, "attack_speed", 0.));
    }
    unit.install_owned_hooks = Some(install_fartooth);
    unit.kit_config = Some(Rc::new(Focus {
        second,
        own_range: unit.range.clone(),
        atk: n(&t[0]["bb"], "atk", 0.15),
        delay: n(&t[0]["bb"], "delay", 10.),
        far: if third {
            n(bb, "damage_scale", 1.25)
        } else {
            1.
        },
        sp: n(tb, "sp", 0.),
        scale: n(tb, "damage_scale", 0.),
        min: n(tb, "min_dist", 1.),
        max: n(tb, "max_dist", 4.5),
    }));
    Ok(())
}

fn install_fartooth(b: &mut Battle, owner: usize) {
    let cfg = b.actors()[owner].unit_config::<Focus>().unwrap();
    let (atk, delay, second, sp) = (cfg.atk, cfg.delay, cfg.second, cfg.sp);
    let h = b.hooks_mut();
    h.on_damage_taken
        .on_owned(owner, 0, false, |b, j, hit, amount| {
            if b.hook_owner() == Some(j) && amount > 0. && !hit.tags.contains(&"hpLoss") {
                let now = b.time();
                b.actor_mut(j).content_mut().insert(Hurt(now));
            }
        });
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).content_mut().insert(Hurt(f64::NEG_INFINITY));
        }
    });
    b.every_owned_effect(owner, 0.1, false, move |b| {
        let a = &b.actors()[owner];
        if !a.alive || a.hidden {
            return true;
        }
        let want =
            b.time() - a.content().get::<Hurt>().map_or(f64::NEG_INFINITY, |h| h.0) >= delay - 1e-9;
        let has = a.buffs.iter().any(|f| f.key == "fartth:focus");
        if want && !has {
            b.actor_mut(owner)
                .put(Buff::new("fartth:focus", serde_json::json!({"atkPct":atk})));
        }
        if !want && has {
            b.actor_mut(owner).remove("fartth:focus");
        }
        true
    });
    let h = b.hooks_mut();
    h.on_damage_hit.on_owned(owner, 0, false, |b, _, hit| {
        let i = b.hook_owner().unwrap();
        if hit.source == Some(i) && b.actors()[i].active && hit.kind == DamageType::Phys {
            hit.can_dodge = false;
        }
    });
    if second {
        h.on_before_attack
            .on_owned(owner, 5, false, |b, i, targets, _, p| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let a = &b.actors()[i];
                let Some(cfg) = a
                    .unit_config::<Focus>()
                    .filter(|c| c.second && a.active && b.has_extra_range(i))
                else {
                    return;
                };
                let ok = |j: usize| {
                    b.actors()[j].blocker().is_some_and(|k| b.actors()[k].alive)
                        || b.inside_range(i, j, &cfg.own_range)
                };
                if !targets.iter().copied().all(ok) {
                    *targets = b
                        .attack_candidates(i, p.priority)
                        .into_iter()
                        .filter(|&j| ok(j))
                        .take(targets.len().max(1))
                        .collect();
                }
            });
    }
    if sp > 0. {
        h.on_damage_taken
            .on_owned(owner, 0, false, |b, j, hit, amount| {
                let i = b.hook_owner().unwrap();
                if hit.source == Some(i)
                    && amount > 0.
                    && hit.is_attack
                    && !hit.off_target
                    && b.actors()[j].is_enemy()
                    && b.actors()[j].alive
                    && b.actors()[j].hp() > 0.
                {
                    let sp = b.actors()[i].unit_config::<Focus>().unwrap().sp;
                    b.gain_skill_points(i, sp, SpSource::Module, SpGainOptions::default());
                }
            });
    }
    h.on_damage_hit.on_owned(owner, 0, false, |b, j, hit| {
        let i = b.hook_owner().unwrap();
        if hit.source != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Focus>() else {
            return;
        };
        if !hit.is_attack {
            return;
        }
        let t = &b.actors()[j];
        if a.active
            && c.far != 1.
            && !b
                .base_range_tiles_of(i)
                .any(|tile| t.body_tile_reach(tile) == 0)
        {
            hit.multiplier *= c.far;
        }
        if c.scale > 0. {
            let d = hypot(t.x - a.x, t.y - a.y);
            hit.multiplier *=
                1. + c.scale * ((d - c.min) / (c.max - c.min).max(1e-6)).clamp(0., 1.);
        }
    });
    if second {
        h.on_skill_tick.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                let mut tiles: Vec<_> = b
                    .actors()
                    .iter()
                    .filter(|a| {
                        a.is_enemy()
                            && a.alive
                            && !a.hidden
                            && a.blocker().is_some_and(|j| b.actors()[j].alive)
                    })
                    .map(|a| (((a.y + 0.5).floor() as i32), ((a.x + 0.5).floor() as i32)))
                    .collect();
                tiles.sort_unstable();
                b.set_extra_range(i, tiles);
            }
        });
        h.on_skill_end.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                b.set_extra_range(i, Vec::new());
            }
        });
    }
}
