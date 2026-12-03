use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, StatusEvent};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_astesi_1", "skchr_astesi_2"];

#[derive(Debug)]
struct Sky {
    max: usize,
    interval: f64,
    aspd: f64,
    fragile: f64,
}

#[derive(Debug, Default)]
struct Stacks {
    elapsed: f64,
    count: usize,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    attack_bonus(skill, bb);
    push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.0));
    if skill.id == "skchr_astesi_2" {
        push_mod(&mut skill.mods, "blockCnt", n(bb, "block_cnt", 0.0));
        skill.attack.enabled = true;
        skill.attack.hit_all_blocked = Some(true);
    }
    let talent = &d["namedTalents"][0]["bb"];
    unit.install_owned_hooks = Some(install_owned);
    unit.kit_config = Some(Rc::new(Sky {
        max: n(talent, "max_stack_cnt", 0.0) as usize,
        interval: n(talent, "interval", 0.0),
        aspd: n(talent, "attack_speed", 0.0),
        fragile: n(&d["traitBb"], "damage_scale", 1.0) - 1.0,
    }));
    Ok(())
}

fn install_owned(b: &mut Battle, i: usize) {
    let sky = b.actors()[i].unit_config::<Sky>().unwrap();
    let fragile = sky.fragile;
    if sky.max > 0 && sky.interval > 0. && sky.aspd != 0. {
        let h = b.hooks_mut();
        h.on_deploy.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                let a = b.actor_mut(i);
                *a.content_mut().get_or_default::<Stacks>() = Stacks::default();
                a.remove("astesi:sky");
            }
        });
        h.on_tick.on_owned(i, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            let a = b.actor_mut(i);
            if !a.alive {
                return;
            }
            let sky = a.unit_config::<Sky>().unwrap();
            let (max, interval, aspd) = (sky.max, sky.interval, sky.aspd);
            let stack = a.content_mut().get_or_default::<Stacks>();
            if stack.count >= max {
                return;
            }
            stack.elapsed += DT;
            let before = stack.count;
            for _ in 0..8 {
                if stack.elapsed + 1e-9 < interval || stack.count >= max {
                    break;
                }
                stack.elapsed -= interval;
                stack.count += 1;
            }
            if stack.count != before {
                let mut buff = Buff::new("astesi:sky", json!({"aspd": aspd * stack.count as f64}));
                buff.persist = true;
                a.put(buff);
            }
        });
    }
    if fragile > 0.0 {
        b.every_owned_effect(i, 0.2, false, move |b| {
            for enemy in b.actors()[i].blocked_enemies().to_vec() {
                let mut status = StatusEvent::new(Status::ArtsFragile, 0.3);
                status.value = Some(fragile);
                b.apply_status(Some(i), enemy, status);
            }
            true
        });
    }
}
