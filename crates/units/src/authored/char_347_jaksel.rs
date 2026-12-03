use super::*;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag};
use std::rc::Rc;

const S1: &str = "skchr_jaksel_1";
const S2: &str = "skchr_jaksel_2";
pub(super) const SKILLS: &[&str] = &[S1, S2];

#[derive(Clone, Copy, Debug)]
struct Jack {
    aspd: f64,
    duration: f64,
    counter: f64,
    interval: f64,
}

#[derive(Debug, Default)]
struct CounterReady(f64);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    for (key, p) in [
        ("jaksel:talentDodge", n(t, "prob", 0.)),
        ("jaksel:moduleDodge", n(&d["traitBb"], "prob", 0.)),
    ] {
        if p > 0. {
            unit.talents.push(Talent::Permanent {
                key: key.into(),
                mods: vec![("dodgePhys".into(), p)],
            });
        }
    }
    skill.attack.enabled = true;
    let counter_skill = skill.id == S2;
    if counter_skill {
        skill.attack.no_attack = true;
        push_mod(
            &mut skill.mods,
            "dodgePhys",
            n(bb, "jaksel_skill_2[evade].prob", 0.),
        );
    } else {
        skill.kind = instant_kind(skill.charges);
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
    }
    unit.install_owned_hooks = Some(install_jaksel);
    unit.kit_config = Some(Rc::new(Jack {
        aspd: n(t, "charge_atk_speed_on_evade.attack_speed", 0.),
        duration: n(t, "charge_atk_speed_on_evade.duration", 0.),
        counter: if counter_skill {
            n(bb, "attack@atk_scale", 0.)
        } else {
            0.
        },
        interval: if counter_skill {
            n(bb, "base_attack_time", 0.)
        } else {
            0.
        },
    }));
    Ok(())
}

fn install_jaksel(b: &mut Battle, owner: usize) {
    let h = b.hooks_mut();
    // The counter reads the interval after the ASPD buff is applied.
    h.on_dodge
        .on_owned(owner, 0, false, |b, i, damage, cancelled| {
            if b.hook_owner() != Some(i) || !cancelled || damage.kind != DamageType::Phys {
                return;
            }
            let c = *b.actors()[i].unit_config::<Jack>().unwrap();
            if c.aspd > 0. && c.duration > 0. {
                let mut buff = Buff::new("jaksel:evadeAspd", serde_json::json!({"aspd": c.aspd}));
                buff.left = c.duration;
                b.actor_mut(i).put(buff);
            }
        });
    h.on_dodge
        .on_owned(owner, 0, false, |b, i, damage, cancelled| {
            if b.hook_owner() != Some(i) || !cancelled || damage.kind != DamageType::Phys {
                return;
            }
            let c = *b.actors()[i].unit_config::<Jack>().unwrap();
            let a = &b.actors()[i];
            let now = b.time();
            if c.counter <= 0.
                || !a.alive
                || a.hidden
                || !a.active
                || a.flag(Flag::Stun)
                || a.flag(Flag::Disarm)
                || a.flag(Flag::Freeze)
                || a.flag(Flag::Sleep)
                || a.content()
                    .get::<CounterReady>()
                    .is_some_and(|r| now + 1e-9 < r.0)
            {
                return;
            }
            let target = damage
                .source
                .filter(|&source| b.unsorted_range_targets(i).contains(&source))
                .or_else(|| {
                    b.actors()
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| e.is_enemy() && e.alive)
                        .min_by_key(|(_, e)| e.body_tile_reach(a.tile()))
                        .map(|(j, _)| j)
                });
            let ready = now + c.interval.max(0.) * a.interval();
            b.actor_mut(i).content_mut().insert(CounterReady(ready));
            if let Some(j) = target {
                let mut event = DamageEvent::new(
                    Some(i),
                    DamageType::Phys,
                    b.actors()[i].attack() * c.counter,
                );
                event.tags.push("jaksel:counter");
                b.deal_damage(j, event);
            }
        });
}
