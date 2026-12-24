use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, PushDirection};

const S1: &str = "skchr_f12yin_1";
const S2: &str = "skchr_f12yin_2";
const S3: &str = "skchr_f12yin_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug, Clone, Copy)]
struct Mountain {
    chance: f64,
    skill_chance: Option<f64>,
    scale: f64,
    weaken: f64,
    duration: f64,
    push: f64,
    speed: f64,
}

#[derive(Debug, Default)]
struct Critical(bool);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let sd = &d["skill"];
    let bb = &sd["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let v = |key, default| n(bb, key, default);
    match skill.id.as_str() {
        S1 => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(v("atk_scale", 1.));
            skill.max_targets = Some(v("max_target", 2.).max(1.) as usize);
        }
        S2 => {
            // 横扫架势: a toggle that changes his stats and range; his attacks hit every enemy he blocks.
            *skill = generic_skill(d)?.ok_or("Mountain S2 definition missing")?;
            skill.ally_targets = Some(false);
            skill.attack.hit_all_blocked = Some(true);
        }
        S3 => {
            skill.range = grid(&sd["rangeGrid"]);
            skill.max_targets = Some(v("attack@max_target", 3.).max(1.) as usize);
            skill.attack.hits = Some(2);
            skill.attack.enabled = true;
            attack_bonus(skill, bb);
            bat_layered(
                &d["skill"],
                &mut skill.mods,
                bat_mod(v("base_attack_time", 0.), unit.stats.bat, false),
            );
        }
        _ => unreachable!(),
    }
    unit.talents.push(Talent::Permanent {
        key: "f12yin:body".into(),
        mods: [
            ("defPct", n(t1, "def", 0.)),
            ("dodgePhys", n(t1, "prob", 0.)),
        ]
        .into_iter()
        .filter(|(_, v)| *v != 0.)
        .map(|(k, v)| (k.into(), v))
        .collect(),
    });
    let dodge = n(tb, "prob", 0.);
    if dodge > 0. {
        unit.talents.push(Talent::Permanent {
            key: "f12yin:moduleX".into(),
            mods: vec![("dodgePhys".into(), dodge)],
        });
    }
    let chance = n(t0, "prob", 0.);
    unit.install_owned_hooks = Some(install_mountain);
    unit.kit_config = Some(std::sync::Arc::new(Mountain {
        chance,
        skill_chance: (skill.id == S3).then(|| v("talent@prob", chance)),
        scale: n(t0, "atk_scale", 1.),
        weaken: n(t0, "atk", 0.),
        duration: n(t0, "duration", 3.),
        push: v("attack@force", 1.),
        speed: n(tb, "attack_speed", 0.),
    }));
    Ok(())
}

fn install_mountain(b: &mut Battle, owner: usize) {
    let speed = b.actors()[owner].unit_config::<Mountain>().unwrap().speed;
    let h = b.hooks_mut();
    h.on_before_attack
        .on_owned(owner, 0, false, |b, i, _, _, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            if let Some(c) = a.unit_config::<Mountain>() {
                let chance = if a.active {
                    c.skill_chance.unwrap_or(c.chance)
                } else {
                    c.chance
                };
                // One roll belongs to the entire attack, across all targets and both S3 hits.
                let crit = chance > 0. && b.rng_draw() < chance;
                b.actor_mut(i).content_mut().get_or_default::<Critical>().0 = crit;
            }
        });
    h.on_attack_scale.on_owned(owner, 0, false, |b, i, amount| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        if a.content.get::<Critical>().is_some_and(|c| c.0) {
            *amount *= a.unit_config::<Mountain>().unwrap().scale;
        }
    });
    // The talent weakens at the first contact; S3's knockback comes with the last.
    h.on_main_attack_hit
        .on_owned(owner, 0, false, |b, i, j, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Mountain>().copied() else {
                return;
            };
            let crit = a.content.get::<Critical>().is_some_and(|c| c.0);
            if crit && c.weaken != 0. && b.actors()[j].alive {
                // The talent multiplies the target's ATK by one plus its negative modifier.
                let mut buff = Buff::new_status(
                    "f12yin:punch",
                    json!({"atkMul": crate::layers::final_scaler(c.weaken)}),
                );
                buff.left = c.duration;
                b.actor_mut(j).put(buff);
            }
        });
    h.on_attack_hit
        .on_owned(owner, 0, false, |b, i, j, impact| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Mountain>().copied() else {
                return;
            };
            let target = &b.actors()[j];
            if target.alive && target.is_enemy() && impact.is_skill() && c.skill_chance.is_some() {
                b.push_enemy(i, j, c.push, PushDirection::Away, false);
            }
        });
    if speed != 0. {
        // The module bonus follows HP: on at 50% or above, off below. It is not a timed buff.
        h.on_hp_tick(owner, move |b, i, ratio| {
            const KEY: &str = "f12yin:module";
            let held = b.actors()[i].buffs().iter().any(|buff| buff.key == KEY);
            let active = ratio + 1e-9 >= 0.5;
            if active && !held {
                b.actor_mut(i).put(Buff::new(KEY, json!({"aspd":speed})));
            } else if !active && held {
                b.actor_mut(i).remove(KEY);
            }
        });
    }
}
