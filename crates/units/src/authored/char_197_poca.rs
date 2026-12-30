use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{Actor, Battle, DamageEvent, Flag, StatusEvent};

const S1: &str = "skcom_atk_up[3]";
const S2: &str = "skchr_poca_2";
const S3: &str = "skchr_poca_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const STUDENT: &str = "talent:poca:students";
const DRIVE: &str = "talent:poca:studentSkills";
const DRIVE_STEP: &str = "poca:driveStep";
const DRIVE_CAP: &str = "poca:driveCap";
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
    penetration: f64,
    extra: f64,
    interval: f64,
    links: usize,
    strikes: usize,
}

#[derive(Debug, Default)]
struct Avalanche {
    cast: u64,
    targets: Vec<usize>,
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
            covers: |id, _, _| STUDENTS.contains(&id),
            sourced: false,
            at_least: 0,
            adds: false,
        });
    }
    let step = n(module, "init_atk", 0.);
    if step > 0. {
        for (key, value) in [(DRIVE_STEP, step), (DRIVE_CAP, n(module, "max_atk", f64::INFINITY))] {
            unit.talents.push(Talent::RosterValue { key, value, covers: |id, _, _| STUDENTS.contains(&id) });
        }
    }
    unit.kit_config = Some(std::sync::Arc::new(Poca {
        heavy_at: n(t0, "value", 3.),
        penetration: n(t0, "def_penetrate", 0.),
        extra: n(t0, "extra_atk_scale", 0.),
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

fn drive(b: &mut Battle, i: usize) {
    let Some(step) = b.roster_value(i, DRIVE_STEP) else { return };
    let Some(cap) = b.roster_value(i, DRIVE_CAP) else { return };
    let busy = b.ally_indices().filter(|&j| {
        let a = &b.actors()[j];
        a.is_alive() && a.active && a.skill_definition().is_some_and(|s| s.kind != SkillKind::Passive)
            && b.roster_value(j, DRIVE_STEP).is_some()
    }).count();
    let amount = (step * busy as f64).min(cap);
    b.hold_stats(i, DRIVE, (amount > 0.).then_some([(simcore_engine::engine::Attr::AtkPct, amount)]));
}

fn link_broken(a: &Actor) -> bool {
    !a.is_alive() || a.is_hidden()
}

fn unbind(b: &mut Battle, i: usize, j: usize) {
    b.end_status(j, Status::Bind, i);
}

fn strike(b: &mut Battle, i: usize, j: usize, cast: u64) -> bool {
    let a = &b.actors()[i];
    if !a.active
        || !a.is_alive()
        || a.flag(Flag::Stun)
        || a.flag(Flag::Silence)
        || link_broken(&b.actors()[j])
        || !a
            .content()
            .get::<Avalanche>()
            .is_some_and(|s| s.cast == cast && s.targets.contains(&j))
    {
        return false;
    }
    b.force_attack(i, Some(&[j]), false);
    true
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if b.roster_value(i, DRIVE_STEP).is_some() {
            recheck_on_deploy(b, i, DRIVE, 0.3, drive);
        }
    });
    h.on_deploy.on(0, false, |b, i, _| drive(b, i));
    h.on_skill_start.on(0, false, |b, i, _| drive(b, i));
    h.on_skill_end.on(0, false, |b, i, _| drive(b, i));
    h.on_damage_hit.from_kit::<Poca>(0, false, |b, j, hit| {
        let Some(i) = hit.source else { return };
        let Some(c) = b.actors()[i].unit_config::<Poca>().copied() else {
            return;
        };
        let target = &b.actors()[j];
        if heavy(target, c) {
            hit.def_ignore_pct += c.penetration;
        }
    });
    h.on_attack_buffs.on(0, false, |b, i, j, _| {
        let Some(c) = b.actors()[i].unit_config::<Poca>().copied() else {
            return;
        };
        let target = &b.actors()[j];
        if c.extra > 0. && heavy(target, c) {
            let mut extra =
                module_arrow(i, b.actors()[i].attack() * c.extra);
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
            if link_broken(&b.actors()[j]) {
                continue;
            }
            let speed = simcore_model::projectile_flight::flight("projectile_chr_poca_s3").speed;
            b.linked_projectile(i, j, speed, move |b, i, j, _| {
                let a = &b.actors()[i];
                if !a.active || a.cannot_use_abilities() || a.flag(Flag::Silence)
                    || !a.content().get::<Avalanche>().is_some_and(|s| s.cast == cast)
                {
                    return;
                }
                b.apply_status(Some(i), j, StatusEvent::own(Status::Bind, a.time_left()));
                if strike(b, i, j, cast) && c.strikes > 1 {
                    let mut remaining = c.strikes - 1;
                    b.schedule_periodic(Cadence::delayed(c.interval), Some(i), move |b| {
                        remaining -= 1;
                        strike(b, i, j, cast) && remaining > 0
                    });
                }
            });
        }
    });
    h.on_skill_tick.when(|_, k| k.id == S3, |b, i, _| {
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

fn module_arrow(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        Some(source),
        DamageType::Phys,
        amount,
        DamagePath::Ranged,
        AttackType::Normal,
    )
}

#[test]
fn module_arrow_classification() {
    let hit = module_arrow(1, 10.);
    assert_eq!(
        (hit.kind, hit.path, hit.attack_type),
        (DamageType::Phys, DamagePath::Ranged, AttackType::Normal),
    );
}
