use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{Battle, DamageEvent, Payload, hooks::Hooks};
use simcore_model::projectile_flight::flight;

pub(super) const SKILLS: &[&str] = &["skcom_quickattack[3]", "skchr_greyy2_2"];
const S2: &str = "skchr_greyy2_2";
/// Collision radius of the S2 ball.
const BALL_R: f64 = 1.0;

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    if skill.id == S2 {
        skill.kind = instant_kind(skill.charges);
    } else {
        attack_bonus(skill, bb);
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.0));
    }
    if n(tb, "attack@enable_third_attack", 0.) != 0. {
        if let Some(shocks) = &mut unit.profile.aftershocks {
            shocks.count = 2;
        }
    }
    unit.kit_config = Some(std::sync::Arc::new(Greyy2 {
        slow_chance: n(t, "attack@prob", 0.0),
        slow_for: n(t, "attack@sluggish", 0.0),
        ball: (skill.id == S2).then(|| Ball {
            interval: n(bb, "interval", 1.5).max(0.05),
            duration: n(bb, "projectile_delay_time", 0.0),
            scale: n(bb, "atk_scale", 0.0),
            chance: n(bb, "prob", 0.0),
            slow: n(bb, "sluggish", 0.0),
        }),
    }));
    Ok(())
}

#[derive(Clone, Copy, Debug)]
struct Greyy2 {
    slow_chance: f64,
    slow_for: f64,
    ball: Option<Ball>,
}

#[derive(Clone, Copy, Debug)]
struct Ball {
    interval: f64,
    duration: f64,
    scale: f64,
    chance: f64,
    slow: f64,
}

/// The first attack instance after an impact begins is its main hit.
fn config(battle: &Battle, i: usize) -> Option<Greyy2> {
    battle.actors()[i].unit_config::<Greyy2>().copied()
}

fn pulse(battle: &mut Battle, shot: Payload, (x, y): (f64, f64), b: Ball) {
    for e in battle.foes_overlapping_circle((x, y), BALL_R) {
        if battle.actors()[e].is_flying() {
            continue;
        }
        let mut hit = shot.hit(battle, DamageType::Arts, shot.attack(battle) * b.scale, DamagePath::Ranged, AttackType::Normal);
        hit.is_skill = true;
        battle.deal_damage(e, hit);
        if battle.actors()[e].alive && b.slow > 0.0 && battle.rng_draw() < b.chance {
            shot.status(battle, e, Status::Sluggish, b.slow);
        }
    }
}

// S2's shot: the ball chases the best ground target at the strike, and where it arrives pulses at once and every
// interval until the delay ends.
fn launch_ball(battle: &mut Battle, i: usize) {
    let Some(b) = config(battle, i).and_then(|c| c.ball) else {
        return;
    };
    let Some(&aim) = battle
        .current_range_targets(i, false, true, None, 1)
        .first()
    else {
        // Without a target no ball is fired and the SP is given back.
        battle.spell_found_no_target(i);
        return;
    };
    let from = battle.actors()[i].position();
    let speed = flight("projectile_chr_greyy2_s2").speed;
    let shot = battle.payload(i);
    battle.projectile_from(i, from, aim, speed, true, move |battle, _, x, y| {
        settle_ball(battle, shot, (x, y), b);
    });
}

fn settle_ball(battle: &mut Battle, shot: Payload, at: (f64, f64), b: Ball) {
    pulse(battle, shot, at, b);
    if !(b.duration > 0.0) {
        return;
    }
    // The ball is not tied to her: it keeps pulsing if she leaves.
    let mut elapsed = 0.0;
    battle.schedule_periodic(Cadence::delayed(b.interval), None, move |battle| {
        elapsed += b.interval;
        if elapsed > b.duration + 1e-9 {
            return false;
        }
        pulse(battle, shot, at, b);
        true
    });
}

// Talent: a main hit on a live target rolls the 停顿.
fn main_hit(battle: &mut Battle, target: usize, d: &mut DamageEvent) {
    let Some(i) = d.source.filter(|_| d.is_attack()) else {
        return;
    };
    let Some(c) = config(battle, i) else { return };
    if d.off_target || d.tags.contains(&"chain") {
        return;
    }
    let target_actor = &battle.actors()[target];
    if !(c.slow_chance > 0.0 && c.slow_for > 0.0) || !target_actor.alive || !target_actor.is_enemy()
    {
        return;
    }
    if battle.rng_draw() < c.slow_chance {
        battle.status(i, target, Status::Sluggish, c.slow_for);
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_damage_hit.from_kit::<Greyy2>(0, false, main_hit);
    hooks.on_skill_spell.on(0, false, |b, i, k| {
        if k.id == S2 {
            launch_ball(b, i);
        }
    });
}
