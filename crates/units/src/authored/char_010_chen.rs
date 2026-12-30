use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, SpGainOptions, SpSource};

const S1: &str = "skchr_chen_1";
const S2: &str = "skchr_chen_2";
const S3: &str = "skchr_chen_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

// Default grids, and the S3 clip length and slash times.
const R3_12: &[[i32; 2]] = &[
    [1, 0],
    [1, 1],
    [0, 0],
    [0, 1],
    [0, 2],
    [0, 3],
    [-1, 0],
    [-1, 1],
];
const CLIP: f64 = 88. / 30.;
const SLASH_AT: [f64; 10] = [0.6, 0.8, 1., 1.2, 1.4, 1.6, 1.8, 2., 2.2, 85. / 30.];
const X_1: &[[i32; 2]] = &[
    [2, 0],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -2],
    [0, -1],
    [0, 0],
    [0, 1],
    [0, 2],
    [-1, -1],
    [-1, 0],
    [-1, 1],
    [-2, 0],
];

#[derive(Debug)]
struct Chen {
    grid: Range,
    slashes: usize,
    scale: f64,
    max_targets: usize,
    stun: f64,
    sp_interval: f64,
    sp: f64,
    self_sp: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Slashes {
    elapsed: f64,
    count: usize,
    target: Option<(usize, u32)>,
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
    let interval = n(t0, "interval", 0.);
    unit.install_owned_hooks = Some(install_talent);
    let sp = n(t0, "sp", 0.);
    // At this module stage the module's own SP gain merges into 呵斥, with the same interval and SP.
    let extra_sp = d["loadout"]["moduleId"] == "uniequip_002_chen" && d["tier"] == 6;
    let scale = n(bb, "atk_scale", 1.);
    match skill.id.as_str() {
        S1 => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
            skill.attack.hits = Some(1);
            skill.attack.attack_scale = Some(scale);
        }
        S2 => {
            skill.kind = instant_kind(skill.charges);
            skill.ally_targets = Some(true);
        }
        _ => {
            skill.duration = CLIP;
            skill.attack.no_attack = true;
            skill.ally_targets = Some(false);
        }
    }
    let mut knife = Mods::new();
    push_mod(&mut knife, "atkPct", n(t1, "atk", 0.));
    push_mod(&mut knife, "defPct", n(t1, "def", 0.));
    push_mod(&mut knife, "dodgePhys", n(t1, "prob", 0.));
    if !knife.is_empty() {
        unit.talents.push(Talent::Permanent {
            key: "talent:chen:knife".into(),
            mods: knife,
        });
    }
    let pierce = n(tb, "def_penetrate_fixed", 0.);
    if pierce != 0. {
        unit.talents.push(Talent::Permanent {
            key: "trait:chen:pierce".into(),
            mods: vec![("defIgnoreFlat".into(), pierce)],
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Chen {
        grid: grid(&d["skill"]["rangeGrid"])
            .unwrap_or_else(|| if skill.id == S2 { R3_12 } else { X_1 }.to_vec()),
        slashes: (n(bb, "times", 10.).floor().max(1.) as usize).min(SLASH_AT.len()),
        scale,
        max_targets: n(bb, "max_target", 1.).floor().max(1.) as usize,
        stun: n(bb, "stun", 0.),
        sp_interval: interval,
        sp,
        self_sp: if extra_sp { sp } else { 0. },
    }));
    Ok(())
}

fn slash_target(b: &Battle, i: usize) -> Option<usize> {
    let c = b.actors()[i].unit_config::<Chen>()?;
    let mut targets = b.grid_targets_unsorted(i, &c.grid, true);
    b.sort_enemy_targets(i, &mut targets, Some(TargetPriority::Nearest));
    targets.first().copied()
}

fn skill_tick(b: &mut Battle, i: usize) {
    let dt = b.dt();
    let Some(c) = b.actors()[i].unit_config::<Chen>() else {
        return;
    };
    let Some(mut slashes) = b.actors()[i]
        .content()
        .get::<Option<Slashes>>()
        .copied()
        .flatten()
    else {
        return;
    };
    slashes.elapsed += dt;
    if slashes.count == c.slashes {
        return;
    }
    if slashes.elapsed + 1e-9 < SLASH_AT[slashes.count] {
        b.actor_mut(i).content_mut().insert(Some(slashes));
        return;
    }
    // Each slash looks for its enemy as it lands, and keeps one that left the original grid.
    let target = slashes.target.and_then(|(j, seq)| {
        let a = &b.actors()[j];
        (a.is_alive() && a.deployment() == seq).then_some(j)
    }).or_else(|| slash_target(b, i));
    let Some(j) = target else {
        b.end_skill(i);
        return;
    };
    slashes.target = Some((j, b.actors()[j].deployment()));
    let (scale, stun, count) = (c.scale, c.stun, c.slashes);
    slashes.count += 1;
    b.actor_mut(i).content_mut().insert(Some(slashes));
    let mut dmg = DamageEvent::classified(
        Some(i), DamageType::Phys, b.actors()[i].attack() * scale,
        DamagePath::Melee,
        AttackType::Normal,
    );
    dmg.is_skill = true;
    dmg.tags = vec!["skill", "slash"];
    b.deal_damage(j, dmg);
    if slashes.count == count && stun > 0. && b.actors()[j].is_alive() {
        b.status(i, j, Status::Stun, stun);
    }
}

#[derive(Debug, Default)]
struct SwordTargets(Vec<simcore_engine::engine::LaunchTarget>);

// Targets are taken once at the cast's start. The list is not refreshed when the hit lands, even if
// some of its slots are empty by then.
fn aim_sword(b: &mut Battle, unit: usize) {
    let Some(c) = b.actors()[unit].unit_config::<Chen>() else {
        return;
    };
    let mut targets = b.grid_targets_unsorted(unit, &c.grid, false);
    for &j in b.actors()[unit].blocked_enemies() {
        let e = &b.actors()[j];
        if e.alive && !e.hidden && !e.flag(Flag::Untargetable) && !targets.contains(&j) {
            targets.push(j);
        }
    }
    b.sort_enemy_targets(unit, &mut targets, None);
    targets.sort_by_key(|&j| b.actors()[j].blocker() != Some(unit));
    targets.extend(b.ally_targets_in_grid(unit, &c.grid));
    targets.truncate(c.max_targets);
    let locked = b.snapshot_targets(unit, &targets).targets;
    b.actor_mut(unit).content_mut().insert(SwordTargets(locked));
}

fn draw_sword(b: &mut Battle, unit: usize) {
    let Some(scale) = b.actors()[unit].unit_config::<Chen>().map(|c| c.scale) else {
        return;
    };
    let locked = b.actor_mut(unit).content_mut().get_or_default::<SwordTargets>();
    for slot in std::mem::take(&mut locked.0) {
        let target = slot.actor;
        // S2: arts first, then physical if the target survives.
        for kind in [DamageType::Arts, DamageType::Phys] {
            if !b.actors()[target].is_alive() || b.actors()[target].deployment() != slot.deployment {
                break;
            }
            let mut hit = DamageEvent::classified(
                Some(unit), kind, b.actors()[unit].attack() * scale,
                DamagePath::Melee,
                AttackType::Normal,
            );
            hit.is_skill = true;
            hit.tags = vec!["skill"];
            b.deal_damage(target, hit);
        }
    }
}

/// Only the active SP effect advances its timer. A waiting effect starts with a full interval.
fn install_talent(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Chen>().unwrap();
    let (interval, sp, extra) = (c.sp_interval, c.sp, c.self_sp);
    if interval <= 0. || sp <= 0. {
        return;
    }
    install_sp_aura(b, i, SpAura {
        key: "chen:reprimand",
        interval,
        grant: simcore_engine::engine::Grant::unranked(sp),
        accepts: |a| matches!(a.skill_sp_type(), Some(SpType::Attack | SpType::Hurt)),
    });
    if extra > 0. {
        recheck_on_deploy(b, i, "chen:self", interval, move |b, i| {
            b.gain_skill_points(i, extra, SpSource::Talent, SpGainOptions::default());
        });
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_attack_buffs.on(0, false, |b, i, j, hit| {
        let a = &b.actors()[i];
        if hit.is_skill()
            && a.skill_definition().is_some_and(|skill| skill.id == S1)
            && b.actors()[j].is_enemy()
            && b.actors()[j].is_alive()
            && let Some(c) = a.unit_config::<Chen>()
            && c.stun > 0.
        {
            b.status(i, j, Status::Stun, c.stun);
        }
    });
    // S3 needs a ground enemy in its area; ground units count even if a slash cannot select them.
    h.on_before_skill_activate
        .on(0, false, |b, i, skill, cancel| {
            if skill.id == S3
                && let Some(c) = b.actors()[i].unit_config::<Chen>()
            {
                *cancel |= !b
                    .side_units_in_grid(i, Some(&c.grid), Some(true), 0, false)
                    .into_iter()
                    .any(|j| !b.actors()[j].is_flying());
            }
        });
    h.on_skill_spell.on(0, false, |b, i, skill| {
        if skill.id == S2 {
            draw_sword(b, i);
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id == S2 {
            aim_sword(b, i);
        }
        if skill.id != S3 {
            return;
        }
        let target = slash_target(b, i).map(|j| (j, b.actors()[j].deployment()));
        let a = b.actor_mut(i);
        let mut buff = Buff::new(&format!("skill:{}", i + 1), Value::Null);
        buff.flags = json!({"invulnerable":true, "noBlock":true});
        a.put(buff);
        a.content_mut().insert(Some(Slashes { target, ..Slashes::default() }));
        b.release_held(i);
    });
    h.on_skill_tick.on_kit::<Chen>(|b, i, skill| {
        if skill.id == S3 {
            skill_tick(b, i);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Chen>().is_some() {
            b.actor_mut(i).content_mut().insert(None::<Slashes>);
        }
    });
    h.on_before_status.on(0, false, |b, _, i, status| {
        if matches!(status.status, Status::Stun | Status::Freeze)
            && b.actors()[i]
                .content()
                .get::<Option<Slashes>>()
                .is_some_and(Option::is_some)
        {
            status.cancel = true;
        }
    });
}
