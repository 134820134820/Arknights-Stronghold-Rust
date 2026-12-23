use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, BuffTicker, DT, DamageEvent, Flag};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_acfend_3"];
const CHECK_INTERVAL: f64 = 0.1; // talent and feedback checks, in seconds
const STRESS_INTERVAL: f64 = 1.; // skill pulse, in seconds
const FEEDBACK: &str = "acfend:feedback";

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
    u.kit_config = Some(Rc::new(Mechanist {
        hp_ratio: n(t, "hp_ratio", 0.),
        extra_def: n(t, "acfend_t_1[extra].def", 0.),
        feedback_speed: n(&d["namedTalents"][1]["bb"], "attack_speed", 0.),
        module_def: n(&d["traitBb"], "def", 0.),
        stress_scale: n(bb, "atk_scale", 0.),
    }));
    u.install_owned_hooks = Some(install_mechanist);
    Ok(())
}

fn toggle_def(b: &mut Battle, i: usize, key: &str, value: f64, want: bool) {
    let u = b.actor_mut(i);
    let has = u.buffs().iter().any(|buff| buff.key == key);
    if want && !has {
        u.put(Buff::new(key, json!({"defPct":value})));
    } else if !want && has {
        u.remove(key);
    }
}

fn check_low_hp(b: &mut Battle, i: usize, c: Mechanist) {
    let u = &b.actors()[i];
    let want = u.is_alive() && !u.is_hidden() && u.hp_ratio() < c.hp_ratio - 1e-9;
    toggle_def(b, i, "acfend:t1:extra", c.extra_def, want);
}

fn check_module(b: &mut Battle) {
    let Some(i) = b.hook_owner() else { return };
    let u = &b.actors()[i];
    if let Some(c) = u.unit_config::<Mechanist>()
        && c.module_def != 0.
    {
        let want = u.is_alive() && !u.is_hidden() && u.is_blocking();
        toggle_def(b, i, "acfend:pro", c.module_def, want);
    }
}

fn check_feedback(b: &mut Battle, target: usize, _: &Buff) {
    if b.actors()[target].blocker.is_none() {
        b.actor_mut(target).remove(FEEDBACK);
    }
}

fn apply_feedback(b: &mut Battle, i: usize, aspd: f64) {
    let u = &b.actors()[i];
    if !u.is_alive() || u.is_hidden() {
        return;
    }
    for j in u.blocked_enemies().to_vec() {
        let e = b.actor_mut(j);
        if !e.is_alive()
            || e.blocker != Some(i)
            || e.buffs().iter().any(|buff| buff.key == FEEDBACK)
        {
            continue;
        }
        let mut buff = Buff::new(FEEDBACK, json!({"aspd":aspd}));
        buff.source = Some(i);
        buff.ticker = Some(BuffTicker {
            interval: CHECK_INTERVAL,
            acc: 0.,
            data: aspd,
            tick: check_feedback,
        });
        e.put(buff);
    }
}

fn stress_tick(b: &mut Battle, i: usize, _: &SkillContent) {
    let Some(c) = b.actors()[i].unit_config::<Mechanist>().copied() else {
        return;
    };
    let timer = &mut b
        .actor_mut(i)
        .content_mut()
        .get_or_default::<StressTime>()
        .0;
    *timer += DT;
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
    if c.extra_def != 0. && c.hp_ratio > 0. {
        b.every_owned_effect(i, CHECK_INTERVAL, false, move |b| {
            check_low_hp(b, i, c);
            true
        });
    }
    if c.feedback_speed != 0. {
        b.every_owned_effect(i, CHECK_INTERVAL, false, move |b| {
            apply_feedback(b, i, c.feedback_speed);
            true
        });
    }
    if c.module_def != 0. {
        b.hooks_mut()
            .on_tick
            .on_owned(i, 0, false, |b, _| check_module(b));
        b.hooks_mut()
            .on_battle_start
            .on_owned(i, 0, false, check_module);
        b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, j, _| {
            if b.hook_owner() == Some(j) {
                check_module(b);
            }
        });
    }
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
