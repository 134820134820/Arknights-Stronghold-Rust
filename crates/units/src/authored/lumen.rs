use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{Battle, Buff, Flag, HealFilter, StatusEvent, stage::COLS};
use simcore_model::grid::rotate_offset;

pub(super) const SKILLS: &[&str] = &["skchr_lumen_1", "skchr_lumen_2", "skchr_lumen_3"];
pub(super) const ABNORMAL: &[&str] = &[
    "stun", "freeze", "cold", "sleep", "silence", "fear", "attract", "tremble", "bind", "levitate",
    "disarm", "palsy", "sluggish", "slow",
];

/// Range 2-3, facing right.
const NEAR: [(i32, i32); 7] = [(1, 0), (1, 1), (0, 0), (0, 1), (0, 2), (-1, 0), (-1, 1)];

#[derive(Debug, Clone, Copy)]
enum HealSkill {
    Rain {
        scale: f64,
        duration: f64,
        interval: f64,
    },
    Group {
        scale: f64,
        count: usize,
    },
    Ammo {
        scale: f64,
    },
}

#[derive(Debug, Clone, Copy)]
struct Lumen {
    skill: HealSkill,
    resist: f64,
    resist_duration: f64,
    high_hp_duration: f64,
    high_hp_ratio: f64,
    emergency_scale: f64,
    emergency_cd: f64,
    far_scale: f64,
}

#[derive(Debug, Default)]
struct LumenState {
    cleanse_attack: bool,
    next_emergency: Option<f64>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let selected = match skill.id.as_str() {
        "skchr_lumen_1" => {
            skill.kind = SkillKind::Instant;
            skill.attack.enabled = true;
            HealSkill::Rain {
                scale: n(bb, "aura.heal_scale", 0.0),
                duration: n(bb, "aura.projectile_life_time", 4.0),
                interval: n(bb, "aura.interval", 1.0).max(0.2),
            }
        }
        "skchr_lumen_2" => {
            skill.kind = instant_kind(skill.charges);
            HealSkill::Group {
                scale: n(bb, "heal_scale", 1.0),
                count: n(bb, "max_target", 2.0).max(1.0) as usize,
            }
        }
        _ => {
            skill.kind = SkillKind::Ammo;
            skill.ammo = n(bb, "attack@trigger_time", 4.0).max(1.0) as usize;
            skill.attack.enabled = true;
            attack_bonus(skill, bb);
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.0));
            HealSkill::Ammo {
                scale: n(bb, "heal_scale", 1.0),
            }
        }
    };
    let resist_duration = n(t0, "status_resistance[limit]", 0.0);
    let taunt = n(tb, "taunt_level", 0.0);
    if taunt != 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "lumen:scope".into(),
            mods: vec![("taunt".into(), taunt)],
        });
    }
    // The scope buffs are installed before the domain buffs.
    let scope_resist = (-n(tb, "one_minus_status_resistance", 0.0)).min(1.0);
    if scope_resist > 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "lumen:scopeResist".into(),
            mods: vec![("statusResistance".into(), scope_resist)],
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Lumen {
        skill: selected,
        resist: (-n(t0, "one_minus_status_resistance", -0.5)).min(1.0),
        resist_duration,
        high_hp_duration: n(
            t0,
            "lumen_t_1[special].status_resistance[limit]",
            resist_duration,
        ),
        high_hp_ratio: n(t0, "hp_ratio", 0.75),
        emergency_scale: n(t1, "heal_scale", 0.0),
        emergency_cd: n(t1, "duration", 12.0),
        far_scale: n(tb, "heal_scale", 0.8),
    }));
    unit.install_owned_hooks = Some(install_owned);
    Ok(())
}

fn is_near(b: &Battle, i: usize, target: usize) -> bool {
    let a = &b.actors()[i];
    let (r, c) = a.tile();
    let keys = NEAR.map(|p| {
        let (dr, dc) = rotate_offset(p, &a.dir);
        ((r + dr) * COLS + c + dc) as u16
    });
    b.body_in_keys(target, &keys)
}

fn in_range(b: &Battle, i: usize, j: usize) -> bool {
    let a = &b.actors()[j];
    a.alive
        && !a.is_enemy()
        && !a.device
        && !a.hidden
        && (i == j || !a.flag(Flag::Isolated))
        && b.in_current_range(i, j)
}

fn ordered_allies(b: &Battle, i: usize, select: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut targets: Vec<_> = (0..b.actors().len())
        .filter(|&j| in_range(b, i, j) && select(j))
        .collect();
    // The S2 group heal and the S3 choice of an ally with an abnormal status both order by HP ratio.
    b.sort_patients(HealFilter::HpRatio, &mut targets);
    targets
}

// An unhurt ally is no patient, whatever its status.
fn abnormal_patient(b: &Battle, i: usize) -> Option<usize> {
    ordered_allies(b, i, |j| {
        b.needs_ally_heal(i, j) && b.actors()[j].buffs().iter().any(|f| f.resistible)
    })
    .first()
    .copied()
}

fn purify(b: &mut Battle, j: usize) {
    let patient = b.actor_mut(j);
    while let Some(seq) = patient.buffs().iter().find(|f| f.resistible).map(|f| f.seq) {
        patient.remove_by_seq(seq);
    }
}

pub(super) fn cleanse(b: &mut Battle, j: usize) {
    for key in ABNORMAL {
        if b.actors()[j].has_catalogue_status(key) {
            b.actor_mut(j).remove(key);
        }
    }
}

/// The rain stays where it lands. Allies lose its effect on leaving and the rain ends with Lumen.
fn pour(b: &mut Battle, i: usize, target: usize, (scale, duration, interval): (f64, f64, f64)) {
    let (x, y) = b.actors()[target].position();
    let key = format!("lumen:rain:{}", i + 1);
    let deployment = b.actors()[i].deployment();
    let end = b.time() + duration;
    let hold = move |b: &mut Battle| {
        let left = end - b.time();
        if left <= 1e-6 {
            return false;
        }
        let dt = b.dt();
        let falls = b.actors()[i].alive && b.actors()[i].deployment() == deployment;
        for a in b.actors_mut() {
            let held = a.buffs().iter().find(|f| f.key == key).map(|f| f.left);
            let inside = falls
                && !a.is_enemy()
                && a.alive
                && !a.hidden
                && !a.device
                && !a.flag(Flag::NoHeal)
                && !a.flag(Flag::Isolated)
                && !a.unit_content().is_some_and(|c| c.profile.no_heal)
                && (a.x - x).abs() <= 1.5
                && (a.y - y).abs() <= 1.5;
            if inside && held.is_none_or(|t| t < left - 1.5 * dt) {
                let mut buff = Buff::new(&key, Value::Null);
                buff.source = Some(i);
                buff.left = left;
                buff.ticker = Some(Cadence::delayed(interval).ticker(scale, rain_tick));
                a.put(buff);
            } else if !inside && held.is_some_and(|t| t <= left + 1.5 * dt) {
                a.remove(&key);
            }
        }
        falls
    };
    if hold(b) {
        b.schedule_periodic(Cadence::delayed(b.dt()), None, hold);
    }
}

fn rain_tick(b: &mut Battle, target: usize, buff: &Buff) {
    let source = buff.source.unwrap();
    if b.actors()[source].alive && b.actors()[target].hp() < b.actors()[target].max_hp() {
        b.heal(
            source,
            target,
            b.actors()[source].s.atk * buff.ticker.unwrap().data,
            false,
        );
    }
}

fn install_owned(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Lumen>().unwrap();
    if matches!(c.skill, HealSkill::Ammo { .. }) {
        b.hooks_mut()
            .on_before_attack
            .on_owned(i, 0, false, |b, i, targets, skill, profile| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let Some(&Lumen {
                    skill: HealSkill::Ammo { scale },
                    ..
                }) = b.actors()[i].unit_config::<Lumen>()
                else {
                    return;
                };
                if !skill {
                    return;
                }
                let target = abnormal_patient(b, i);
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<LumenState>()
                    .cleanse_attack = target.is_some();
                profile.preserve_ammo = target.is_none();
                if let Some(target) = target {
                    targets.clear();
                    targets.push(target);
                    profile.heal_scale = scale;
                }
            });
    }
    b.hooks_mut()
        .on_heal
        .modifier(i, -10, |b, i, target, amount, opts| {
            let owner = b.hook_owner().unwrap();
            if i != Some(owner) {
                return;
            }
            let i = owner;
            let Some(cfg) = b.actors()[i].unit_config::<Lumen>() else {
                return;
            };
            if opts.regen {
                return;
            }
            if !is_near(b, i, target) {
                *amount *= cfg.far_scale;
            }
            if cfg.resist <= 0.0 || cfg.resist_duration <= 0.0 {
                return;
            }
            let duration = if b.actors()[target].hp_ratio() >= cfg.high_hp_ratio {
                cfg.high_hp_duration
            } else {
                cfg.resist_duration
            };
            let mut event = StatusEvent::new(Status::Resist, duration);
            event.value = Some(cfg.resist);
            b.apply_status(Some(i), target, event);
        });
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(cooldown) = b.actors()[i].unit_config::<Lumen>().map(|c| c.emergency_cd) else {
            return;
        };
        let next = b.time() + cooldown;
        b.actor_mut(i).content_mut().get_or_default::<LumenState>().next_emergency = Some(next);
    });
    b.hooks_mut()
        .on_status_applied
        .on_owned(i, 0, false, |b, _, target, event, _| {
            if b.actors()[target].is_enemy() || !event.resistible {
                return;
            }
            let now = b.time();
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            let Some(cfg) = a.unit_config::<Lumen>().filter(|c| c.emergency_scale > 0.0) else {
                return;
            };
            if !a.alive
                || !b.in_current_range(i, target)
                || !b.needs_ally_heal(i, target)
                || a.content
                    .get::<LumenState>()
                    .and_then(|s| s.next_emergency)
                    .is_some_and(|next| now < next)
            {
                return;
            }
            let (amount, next) = (a.s.atk * cfg.emergency_scale, now + cfg.emergency_cd);
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<LumenState>()
                .next_emergency = Some(next);
            b.heal(i, target, amount, false);
        });
    if matches!(c.skill, HealSkill::Group { .. }) {
        b.hooks_mut()
            .on_skill_open
            .on_owned(i, 0, false, |b, i, _| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let a = &b.actors()[i];
                let Some(&Lumen {
                    skill: HealSkill::Group { count, .. },
                    ..
                }) = a.unit_config::<Lumen>()
                else {
                    return;
                };
                let mut targets = ordered_allies(b, i, |j| b.needs_ally_heal(i, j));
                // S2 takes its patients when the cast starts and heals them when the spell fires.
                targets.truncate(count);
                b.set_spell_targets(i, targets);
            });
        b.hooks_mut()
            .on_skill_spell
            .on_owned(i, 0, false, |b, i, _| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let a = &b.actors()[i];
                let Some(&Lumen {
                    skill: HealSkill::Group { scale, .. },
                    ..
                }) = a.unit_config::<Lumen>()
                else {
                    return;
                };
                let charged = a.charged_cast();
                for target in b.spell_targets(i) {
                    if !b.actors()[target].alive {
                        continue;
                    }
                    b.heal(i, target, b.actors()[i].s.atk * scale, false);
                    if charged {
                        purify(b, target);
                    }
                }
            });
    } else {
        b.hooks_mut()
            .on_attack_heal
            .on_owned(i, 0, false, |b, i, target, skill, _, _| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let Some(cfg) = b.actors()[i].unit_config::<Lumen>() else {
                    return;
                };
                if !skill {
                    return;
                }
                match cfg.skill {
                    HealSkill::Ammo { .. } => {
                        if b.actors()[i]
                            .content
                            .get::<LumenState>()
                            .is_some_and(|s| s.cleanse_attack)
                        {
                            purify(b, target);
                        }
                    }
                    HealSkill::Rain {
                        scale,
                        duration,
                        interval,
                    } if scale > 0.0 && duration > 0.0 => {
                        pour(b, i, target, (scale, duration, interval));
                    }
                    _ => {}
                }
            });
    }
}
