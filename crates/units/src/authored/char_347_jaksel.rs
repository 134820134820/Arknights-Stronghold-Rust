use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{Actor, Battle, Buff, DamageEvent, Flag};
use simcore_model::{clip::playback_scale, wave_content::event_steps_from};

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

/// The counter: its clip over the attack interval, and its strike.
const COUNTER_CLIP: f64 = 20. / 30.;
const COUNTER_EVENT: f32 = 10. / 30.;

/// When the counter's cooldown is over and until when its clip plays.
#[derive(Debug, Default)]
struct Counter {
    ready: f64,
    busy: f64,
}

fn in_skill(a: &Actor) -> bool {
    a.alive && !a.hidden && a.active
}

fn can_counter(a: &Actor) -> bool {
    in_skill(a) && !a.flag(Flag::Stun) && !a.flag(Flag::Disarm)
}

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
    unit.kit_config = Some(std::sync::Arc::new(Jack {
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
        .on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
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
        .on_owned(owner, 0, false, |b, i, _| {
            let (dt, frame) = (b.dt(), b.frame());
            if b.hook_owner() != Some(i) {
                return;
            }
            let c = *b.actors()[i].unit_config::<Jack>().unwrap();
            let a = &b.actors()[i];
            let now = b.time();
            if c.counter <= 0.
                || !can_counter(a)
                || a.content()
                    .get::<Counter>()
                    .is_some_and(|r| now + 1e-9 < r.ready.max(r.busy))
            {
                return;
            }
            // The counterattack chooses its own target and cannot hit flying enemies.
            let Some(j) = b
                .attack_candidates(i, None)
                .into_iter()
                .find(|&j| !b.actors()[j].is_flying())
            else {
                return;
            };
            let scale = playback_scale(COUNTER_CLIP, None, None, a.interval(), a.slow_down());
            let mut hit_at = now + f64::from(event_steps_from(frame, COUNTER_EVENT, 0., 1. / scale as f32)) * dt;
            let deployment = a.deployment();
            let clip_end = now + (COUNTER_CLIP * scale / dt).round() * dt;
            let counter = Counter {
                ready: now + c.interval.max(0.) * a.interval(),
                busy: clip_end,
            };
            b.actor_mut(i).content_mut().insert(counter);
            b.schedule_periodic(Cadence::delayed(dt), Some(i), move |b| {
                let a = b.actor_mut(i);
                if !in_skill(a) || a.deployment() != deployment {
                    a.content_mut().get_or_default::<Counter>().busy = 0.;
                    return false;
                }
                if a.flag(Flag::Stun) && b.time() + 1e-9 < hit_at {
                    hit_at = clip_end;
                }
                if b.time() + 1e-9 < hit_at {
                    return true;
                }
                let amount = b.actors()[i].attack() * c.counter;
                if b.actors()[j].alive {
                    let mut event = DamageEvent::classified(
                        Some(i), DamageType::Phys, amount,
                        DamagePath::Melee,
                        AttackType::Normal,
                    );
                    event.tags.push("jaksel:counter");
                    b.deal_damage(j, event);
                }
                false
            });
        });
}
