use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_sharp2_1"];

#[derive(Debug)]
struct Sharp {
    count: usize,
    speed: f64,
    loss_scale: f64,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    attack_bonus(s, bb);
    push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.));
    s.max_targets = Some(n(bb, "attack@max_target", 2.).max(1.) as usize);
    s.attack.enabled = true;
    s.attack.ignore_ranged_scale = true;
    s.attack.ranged_scale_at_launch = true;
    let mut mods = Vec::new();
    push_mod(&mut mods, "atkPct", n(t0, "atk", 0.));
    push_mod(&mut mods, "dodgeArts", n(t0, "prob", 0.));
    if !mods.is_empty() {
        u.talents.push(Talent::Permanent {
            key: "sharp2:t1".into(),
            mods,
        });
    }
    u.kit_config = Some(Rc::new(Sharp {
        count: n(t1, "cnt", 2.).max(1.) as usize,
        speed: n(t1, "attack_speed", 0.),
        loss_scale: n(&d["moduleTalents"], "magic_atk_scale", 0.),
    }));
    u.install_owned_hooks = Some(install_sharp);
    Ok(())
}

fn check_speed(b: &mut Battle) {
    let Some(i) = b.hook_owner() else { return };
    let u = &b.actors()[i];
    let Some(c) = u.unit_config::<Sharp>() else {
        return;
    };
    let key = "sharp2:t2";
    let want = u.is_alive() && !u.is_hidden() && b.range_has(i, false, c.count);
    let has = u.buffs().iter().any(|buff| buff.key == key);
    if want && !has {
        let speed = c.speed;
        b.actor_mut(i).put(Buff::new(key, json!({"aspd":speed})));
    } else if !want && has {
        b.actor_mut(i).remove(key);
    }
}

fn install_sharp(b: &mut Battle, i: usize) {
    let scale = b.actors()[i].unit_config::<Sharp>().unwrap().loss_scale;
    b.hooks_mut()
        .on_tick
        .on_owned(i, 0, false, |b, _| check_speed(b));
    b.hooks_mut()
        .on_battle_start
        .on_owned(i, 0, false, check_speed);
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, j, _| {
        if b.hook_owner() == Some(j) {
            check_speed(b);
        }
    });
    if scale > 0. {
        b.hooks_mut()
            .on_damage_taken
            .on_owned(i, 0, false, |b, j, hit, _| {
                let Some(i) = b.hook_owner().filter(|&i| hit.source == Some(i)) else {
                    return;
                };
                let u = &b.actors()[i];
                let Some(c) = u.unit_config::<Sharp>() else {
                    return;
                };
                let e = &b.actors()[j];
                if u.is_alive()
                    && !u.is_hidden()
                    && e.is_enemy()
                    && e.is_alive()
                    && e.hp() > 0.
                    && !hit.tags.contains(&"hpLoss")
                {
                    // Deal additional arts damage after applying the
                    // target's resistance. Deduct it directly from HP
                    // without triggering another round of damage effects.
                    b.lose_hp_credited(
                        j,
                        u.s.atk * c.loss_scale,
                        DamageType::Arts,
                        Some(i),
                        Some(i),
                        &["module", "sharp2:lorx", "addition"],
                    );
                }
            });
    }
}
