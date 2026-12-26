use super::*;
use serde_json::json;
use simcore_engine::engine::{Attr, Battle, DamageEvent, Flag};

pub(super) const SKILLS: &[&str] = &["skchr_acfend_3"];

const STRESS_INTERVAL: f64 = 1.; // Seconds between the skill's pulses.


#[derive(Clone, Copy, Debug)]
struct Mechanist {
    hp_ratio: f64,
    extra_def: f64,
    feedback_speed: f64,
    module_def: f64,
    stress_scale: f64,
}

#[derive(Default, Debug)]
struct StressTime(f64);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let mut mods = Vec::new();
    push_mod(&mut mods, "defPct", n(t, "def", 0.));
    if !mods.is_empty() {
        u.talents.push(Talent::Permanent {
            key: "acfend:t1".into(),
            mods,
        });
    }
    push_mod(&mut s.mods, "defPct", n(bb, "def", 0.));
    push_mod(&mut s.mods, "blockCnt", n(bb, "block_cnt", 0.));
    u.kit_config = Some(std::sync::Arc::new(Mechanist {
        hp_ratio: n(t, "hp_ratio", 0.),
        extra_def: n(t, "acfend_t_1[extra].def", 0.),
        feedback_speed: n(&d["namedTalents"][1]["bb"], "attack_speed", 0.),
        module_def: n(&d["traitBb"], "def", 0.),
        stress_scale: n(bb, "atk_scale", 0.),
    }));
    u.install_owned_hooks = Some(install_mechanist);
    Ok(())
}

/// DEF while she is hurt below the threshold, DEF while blocking, and slower attacks for the enemies she blocks.
fn hold_talents(b: &mut Battle, i: usize, c: Mechanist) {
    let u = &b.actors()[i];
    let up = u.is_alive() && !u.is_hidden();
    let low = up && c.hp_ratio > 0. && c.extra_def != 0. && u.hp_ratio() < c.hp_ratio - 1e-9;
    let guard = up && c.module_def != 0. && u.is_blocking();
    b.hold_stats(i, "acfend:t1:extra", low.then(|| [(Attr::DefPct, c.extra_def)]));
    b.hold_stats(i, "acfend:pro", guard.then(|| [(Attr::DefPct, c.module_def)]));
    if c.feedback_speed != 0. {
        let all = 0..b.actors().len();
        b.lease_strongest(
            all,
            "acfend:feedback",
            i,
            c.feedback_speed,
            |b, j| up && b.actors()[j].is_alive() && b.actors()[j].blocker == Some(i),
            |_, _| json!({"aspd":c.feedback_speed}),
        );
    }
}

fn stress_tick(b: &mut Battle, i: usize, _: &SkillContent) {
    let dt = b.dt();
    let Some(c) = b.actors()[i].unit_config::<Mechanist>().copied() else {
        return;
    };
    let timer = &mut b
        .actor_mut(i)
        .content_mut()
        .get_or_default::<StressTime>()
        .0;
    *timer += dt;
    if *timer + 1e-6 < STRESS_INTERVAL {
        return;
    }
    *timer -= STRESS_INTERVAL;
    let blocked: Vec<_> = b.actors()[i]
        .blocked_enemies()
        .iter()
        .copied()
        .filter(|&j| {
            let e = &b.actors()[j];
            e.blocker == Some(i)
                && e.is_alive()
                && !e.is_hidden()
                && !e.flag(Flag::Untargetable)
                && !e.flag(Flag::Sleep)
                && !e.stealthed()
        })
        .collect();
    for j in blocked {
        let mut hit = DamageEvent::new(
            Some(i),
            DamageType::Arts,
            b.actors()[i].s.atk * c.stress_scale,
        );
        hit.is_skill = true;
        hit.tags = vec!["skill", "stress"];
        b.deal_damage(j, hit);
    }
}

fn install_mechanist(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Mechanist>().unwrap();
    b.hold_block_aura(i, move |b| hold_talents(b, i, c));
    let h = b.hooks_mut();
    h.on_skill_open.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if b.actors()[i].unit_config::<Mechanist>().is_some() {
            b.actor_mut(i).content_mut().insert(StressTime::default());
        }
    });
    h.on_skill_tick.on_owned(i, 0, false, |b, i, skill| {
        if b.hook_owner() == Some(i) {
            stress_tick(b, i, skill);
        }
    });
}
