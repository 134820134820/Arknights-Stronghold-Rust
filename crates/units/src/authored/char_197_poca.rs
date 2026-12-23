// 早露.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Buff, DamageEvent, Flag};
use simcore_model::math::hypot;
use std::rc::Rc;

const S1: &str = "skcom_atk_up[3]";
const S2: &str = "skchr_poca_2";
const S3: &str = "skchr_poca_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const STUDENT: &str = "talent:poca:students";
const DRIVE: &str = "talent:poca:studentSkills";
const STUDENT_TICK: f64 = 0.3; // seconds between student checks
/// Members of 【乌萨斯学生自治团】.
const STUDENTS: &[&str] = &[
    "char_196_sunbr",
    "char_115_headbr",
    "char_194_leto",
    "char_405_absin",
    "char_195_glassb",
    "char_197_poca",
    "char_1051_headb2",
];

#[derive(Clone, Copy, Debug)]
struct Poca {
    heavy_at: f64,
    heavy_scale: f64,
    penetration: f64,
    extra: f64,
    drive_step: f64,
    drive_cap: f64,
    distance_bonus: f64,
    distance_min: f64,
    distance_max: f64,
    interval: f64,
    links: usize,
    strikes: usize,
}

#[derive(Debug, Default)]
struct Avalanche {
    cast: u64,
    targets: Vec<usize>,
    left: usize,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let module = &d["moduleTalents"];
    let trait_bb = &d["traitBb"];
    let interval = n(bb, "hit_interval", 1.).max(0.1);
    skill.kind = SkillKind::Duration;
    push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
    if skill.id == S2 {
        skill.max_targets = Some(n(bb, "attack@max_target", 2.).floor().max(1.) as usize);
    } else if skill.id == S3 {
        skill.attack.enabled = true;
        skill.attack.no_attack = true;
        skill.attack.projectile = Some(Projectile::Beam);
    }
    // 学生楷模: a permanent buff on her team's students, applied before the bonds' buffs.
    let student_atk = n(t1, "atk", 0.);
    if student_atk.is_finite() && student_atk != 0. {
        unit.talents.push(Talent::RosterPermanent {
            key: STUDENT.into(),
            mods: vec![("atkPct".into(), student_atk)],
            characters: STUDENTS,
            sourced: false,
        });
    }
    unit.kit_config = Some(Rc::new(Poca {
        heavy_at: n(t0, "value", 3.),
        heavy_scale: if d["moduleActive"] == true {
            n(t0, "atk_scale", 1.)
        } else {
            1.
        },
        penetration: n(t0, "def_penetrate", 0.),
        extra: n(t0, "extra_atk_scale", 0.),
        drive_step: n(module, "init_atk", 0.),
        drive_cap: n(module, "max_atk", f64::INFINITY),
        distance_bonus: n(trait_bb, "damage_scale", 0.),
        distance_min: n(trait_bb, "min_dist", 1.),
        distance_max: n(trait_bb, "max_dist", 4.5),
        interval,
        links: n(bb, "max_target", 3.).floor().max(1.) as usize,
        strikes: (n(bb, "hit_duration", skill.duration) / interval)
            .floor()
            .max(1.) as usize,
    }));
    Ok(())
}

fn heavy(a: &Actor, c: Poca) -> bool {
    a.is_enemy() && a.mass() >= c.heavy_at
}

/// Count this player's student-group
/// operators using a skill. Refresh
/// every 0.3 seconds and whenever
/// a student starts a skill.
fn team(b: &Battle, i: usize) -> Vec<usize> {
    let seat = b.actors()[i].field_seat();
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, ally)| {
            ally.is_operator()
                && ally.field_seat() == seat
                && ally
                    .unit_content()
                    .is_some_and(|unit| is_student(&unit.character_id))
        })
        .map(|(j, _)| j)
        .collect()
}

fn drive(b: &mut Battle, i: usize, c: Poca) {
    let team = team(b, i);
    let busy = team
        .iter()
        .filter(|&&j| {
            let a = &b.actors()[j];
            a.is_alive()
                && a.active
                && a.skill_definition()
                    .is_some_and(|s| s.kind != SkillKind::Passive)
        })
        .count();
    let amount = (c.drive_step * busy as f64).min(c.drive_cap);
    for j in team {
        let a = b.actor_mut(j);
        let held = a.buffs().iter().find(|buff| buff.key == DRIVE);
        if amount <= 0. {
            if held.is_some() {
                a.remove(DRIVE);
            }
        } else if held.is_none_or(|buff| n(buff.mods(), "atkPct", 0.) != amount) {
            let mut buff = Buff::new(DRIVE, json!({"atkPct":amount}));
            buff.source = Some(i);
            buff.persist = true;
            a.put(buff);
        }
    }
}

fn link_broken(a: &Actor) -> bool {
    !a.is_alive() || a.is_hidden()
}

fn unbind(b: &mut Battle, i: usize, j: usize) {
    let a = b.actor_mut(j);
    if let Some(seq) = a
        .buffs()
        .iter()
        .find(|buff| buff.key == "bind" && buff.source == Some(i))
        .map(|buff| buff.seq)
    {
        a.remove_by_seq(seq);
    }
}

fn strike(b: &mut Battle, i: usize, cast: u64) -> bool {
    let a = &b.actors()[i];
    let Some(links) = a
        .content()
        .get::<Avalanche>()
        .filter(|links| a.active && links.cast == cast && links.left > 0)
    else {
        return false;
    };
    let targets: Vec<_> = links
        .targets
        .iter()
        .copied()
        .filter(|&j| !link_broken(&b.actors()[j]))
        .collect();
    if a.is_alive() && !a.is_hidden() && !a.flag(Flag::Stun) && !targets.is_empty() {
        if let Some(links) = b.actor_mut(i).content_mut().get_mut::<Avalanche>() {
            links.left -= 1;
        }
        b.force_attack(i, Some(&targets), false);
    }
    true
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Poca>().copied() else {
            return;
        };
        if c.drive_step > 0. {
            b.every_owned_effect(i, STUDENT_TICK, true, move |b| {
                drive(b, i, c);
                true
            });
            b.hooks_mut()
                .on_skill_start
                .on_owned(i, 0, false, |b, caster, _| {
                    if let Some(i) = b.hook_owner()
                        && let Some(config) = b.actors()[i].unit_config::<Poca>().copied()
                        && team(b, i).contains(&caster)
                    {
                        drive(b, i, config);
                    }
                });
        }
    });
    h.on_damage_hit.on(0, false, |b, j, hit| {
        let Some(i) = hit.source else { return };
        let Some(c) = b.actors()[i].unit_config::<Poca>().copied() else {
            return;
        };
        let target = &b.actors()[j];
        if !target.is_enemy() {
            return;
        }
        if heavy(target, c) {
            hit.def_ignore_pct += c.penetration;
            if hit.is_attack {
                hit.amount *= c.heavy_scale;
            }
        }
        if hit.is_attack && c.distance_bonus > 0. {
            let source = &b.actors()[i];
            let distance = hypot(target.x - source.x, target.y - source.y);
            let scaled = (distance - c.distance_min) / (c.distance_max - c.distance_min).max(1e-6);
            hit.multiplier *= 1. + c.distance_bonus * scaled.clamp(0., 1.);
        }
    });
    h.on_damage_taken.on(0, false, |b, j, hit, _| {
        let Some(i) = hit.source.filter(|_| hit.is_attack) else {
            return;
        };
        let Some(c) = b.actors()[i].unit_config::<Poca>().copied() else {
            return;
        };
        let target = &b.actors()[j];
        if c.extra > 0. && target.is_alive() && target.hp() > 0. && heavy(target, c) {
            let mut extra =
                DamageEvent::new(Some(i), DamageType::Phys, b.actors()[i].attack() * c.extra);
            extra.tags = vec!["talent", "poca:extra"];
            b.deal_damage(j, extra);
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id != S3 {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Poca>().copied() else {
            return;
        };
        let targets =
            b.current_range_targets(i, true, false, Some(TargetPriority::Heaviest), c.links);
        let state = b.actor_mut(i).content_mut().get_or_default::<Avalanche>();
        state.cast += 1;
        state.left = c.strikes;
        state.targets = targets;
    });
    // S3 chooses its targets at the start of the cast; the binding and the strikes begin at the spell point.
    h.on_skill_spell.on(0, false, |b, i, skill| {
        if skill.id != S3 {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Poca>().copied() else {
            return;
        };
        let Some(state) = b.actors()[i].content().get::<Avalanche>() else {
            return;
        };
        let cast = state.cast;
        for j in state.targets.clone() {
            if !link_broken(&b.actors()[j]) {
                b.status(i, j, Status::Bind, skill.duration);
            }
        }
        b.after_effect(0., false, move |b| {
            if strike(b, i, cast) {
                b.every_owned_effect(i, c.interval, false, move |b| strike(b, i, cast));
            }
        });
    });
    h.on_skill_tick.on(0, false, |b, i, skill| {
        if skill.id != S3 {
            return;
        }
        let a = &b.actors()[i];
        if a.flag(Flag::Stun) || a.flag(Flag::Silence) {
            b.end_skill(i);
            return;
        }
        let Some(state) = a.content().get::<Avalanche>() else {
            return;
        };
        let (lost, kept): (Vec<_>, Vec<_>) = state
            .targets
            .iter()
            .copied()
            .partition(|&j| link_broken(&b.actors()[j]));
        for j in lost {
            unbind(b, i, j);
        }
        let done = kept.is_empty();
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Avalanche>()
            .targets = kept;
        if done {
            b.end_skill(i);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(state) = b.actor_mut(i).content_mut().get_mut::<Avalanche>() {
            for j in std::mem::take(&mut state.targets) {
                unbind(b, i, j);
            }
        }
    });
}
