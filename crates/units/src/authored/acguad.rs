use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, hooks::Subscription};
use std::rc::Rc;

const S3: &str = "skchr_acguad_3";
pub(super) const SKILLS: &[&str] = &[S3];
const STACK: &str = "acguad:s3stack";
const STEADY: &str = "acguad:t2";

#[derive(Clone, Copy, Debug)]
struct Sharp {
    delay: f64,
    speed: f64,
    layer: f64,
    cap: usize,
}

#[derive(Default, Debug)]
struct SkillState {
    last_target: Option<usize>,
    undying: Option<Subscription>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    skill.kind = SkillKind::Duration;
    attack_bonus(skill, bb);
    let mut mods = Vec::new();
    push_mod(&mut mods, "atkPct", n(t0, "atk", 0.));
    push_mod(&mut mods, "dodgePhys", n(t0, "prob", 0.));
    if !mods.is_empty() {
        u.talents.push(Talent::Permanent {
            key: "acguad:t1".into(),
            mods,
        });
    }
    let scale = n(&d["traitBb"], "atk_scale", 0.);
    if scale > 0. {
        u.profile.blocked_scale = scale;
    }
    u.install_owned_hooks = Some(install_sharp);
    u.kit_config = Some(Rc::new(Sharp {
        delay: n(t1, "interval", 30.),
        speed: n(t1, "attack_speed", 0.),
        layer: n(bb, "atk_each_stack", 0.),
        cap: n(bb, "max_atk_stack_cnt", 8.).floor().max(1.) as usize,
    }));
    Ok(())
}

fn refresh_steady(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Sharp>().copied() else {
        return;
    };
    let want = a.alive && !a.hidden && b.time() - a.deployed_at() >= c.delay - 1e-9;
    let have = a.buffs().iter().any(|f| f.key == STEADY);
    if want && !have {
        b.actor_mut(i)
            .put(Buff::new(STEADY, json!({"aspd": c.speed})));
    } else if !want && have {
        b.actor_mut(i).remove(STEADY);
    }
}

fn clear_layers(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    a.remove(STACK);
    a.content_mut().get_or_default::<SkillState>().last_target = None;
}

fn install_sharp(b: &mut Battle, i: usize) {
    let layer = b.actors()[i].unit_config::<Sharp>().unwrap().layer;
    let h = b.hooks_mut();
    h.on_tick.on_owned(i, 0, false, |b, _| {
        refresh_steady(b, b.hook_owner().unwrap());
    });
    h.on_battle_start.on_owned(i, 0, false, |b| {
        refresh_steady(b, b.hook_owner().unwrap());
    });
    h.on_deploy.on_owned(i, 0, false, |b, i, initial| {
        if b.hook_owner() == Some(i) && !initial {
            refresh_steady(b, i);
        }
    });
    h.on_skill_open.on_owned(i, 0, false, |b, i, skill| {
        if b.hook_owner() != Some(i) || skill.id != S3 {
            return;
        }
        clear_layers(b, i);
        remove_undying(b, i);
        let handle = b
            .hooks_mut()
            .on_fatal
            .on_owned(i, 10, false, |b, i, _, _, prevented| {
                if b.hook_owner() == Some(i) && b.actors()[i].active {
                    *prevented = true;
                }
            });
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<SkillState>()
            .undying = Some(handle);
    });
    // S3 onEnd: before the skill's mods are removed.
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            remove_undying(b, i);
            clear_layers(b, i);
        }
    });
    if layer > 0. {
        h.on_before_attack
            .on_owned(i, -100, false, |b, i, targets, _, _| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let a = &b.actors()[i];
                let Some(c) = a
                    .unit_config::<Sharp>()
                    .copied()
                    .filter(|c| a.active && c.layer > 0.)
                else {
                    return;
                };
                let Some(target) = targets.iter().copied().find(|&j| b.actors()[j].alive) else {
                    return;
                };
                let a = b.actor_mut(i);
                let last = a.content_mut().get_or_default::<SkillState>();
                if last.last_target != Some(target) {
                    last.last_target = Some(target);
                    a.remove(STACK);
                }
                let mut buff = Buff::new(STACK, json!({"atkPct": c.layer}));
                buff.stacks = a
                    .buffs()
                    .iter()
                    .find(|f| f.key == STACK)
                    .map_or(1, |f| (f.stacks + 1).min(c.cap));
                a.put(buff);
            });
    }
}

fn remove_undying(b: &mut Battle, i: usize) {
    if let Some(handle) = b
        .actor_mut(i)
        .content_mut()
        .get_or_default::<SkillState>()
        .undying
        .take()
    {
        handle.remove();
    }
}
